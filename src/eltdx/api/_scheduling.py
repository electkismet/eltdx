"""Bounded scheduling for Python callbacks and custom executors."""

from __future__ import annotations

from concurrent.futures import FIRST_COMPLETED, Future, ThreadPoolExecutor, wait
from contextlib import contextmanager
from threading import Condition, Lock, RLock, current_thread, local
import weakref

from eltdx.exceptions import ConnectionClosedError


_DEFAULT_EXECUTOR = ThreadPoolExecutor
_EXECUTOR_LOCK = RLock()
_WORKER_CONTEXT = local()


class _SharedExecutor:
    def __init__(self, capacity):
        self._max_workers = capacity
        self._executor = _DEFAULT_EXECUTOR(max_workers=capacity)
        self._condition = Condition()
        self._pending = 0
        self._closed = False

    def submit(self, query, item):
        with self._condition:
            while self._pending >= self._max_workers and not self._closed:
                self._condition.wait()
            if self._closed:
                raise RuntimeError("cannot schedule new futures after shutdown")
            self._pending += 1
        try:
            future = self._executor.submit(self._invoke, query, item)
        except BaseException:
            self._release(None)
            raise
        future.add_done_callback(self._release)
        return future

    def _invoke(self, query, item):
        previous = getattr(_WORKER_CONTEXT, "executor", None)
        _WORKER_CONTEXT.executor = self
        try:
            return query(item)
        finally:
            _WORKER_CONTEXT.executor = previous

    def _release(self, future):
        with self._condition:
            self._pending -= 1
            self._condition.notify_all()

    def shutdown(self, wait=True):
        with self._condition:
            self._closed = True
            self._condition.notify_all()
        self._executor.shutdown(
            wait=wait and current_thread() not in self._executor._threads,
            cancel_futures=True,
        )


class _BatchExecutor:
    def __init__(self, executor, workers):
        self._executor = executor
        self._max_workers = min(workers, executor._max_workers)
        self._pending = set()
        self._lock = Lock()

    def submit(self, query, item):
        future = self._executor.submit(query, item)
        with self._lock:
            self._pending.add(future)
        future.add_done_callback(self._discard)
        return future

    def _discard(self, future):
        with self._lock:
            self._pending.discard(future)

    def finish(self):
        with self._lock:
            pending = tuple(self._pending)
        for future in pending:
            try:
                future.result()
            except BaseException:
                pass


class _InlineExecutor:
    _max_workers = 1

    def submit(self, query, item):
        future = Future()
        try:
            future.set_result(query(item))
        except BaseException as error:
            future.set_exception(error)
        return future


class _ExecutorRegistry:
    def __init__(self):
        self.executors = {}
        self.closers = []
        self._closing = False

    def close(self, callback, arguments, keywords):
        with _EXECUTOR_LOCK:
            managing = not self._closing
            if managing:
                self._closing = True
            closers = tuple(self.closers)
        failure = None
        result = None
        try:
            try:
                if callback is not None:
                    result = callback(*arguments, **keywords)
            except BaseException as error:
                failure = error
            if managing:
                for reference in closers:
                    closer = reference()
                    if closer is not None:
                        try:
                            closer()
                        except BaseException as error:
                            if failure is None:
                                failure = error
                self.shutdown()
            if failure is not None:
                raise failure
            return result
        finally:
            if managing:
                with _EXECUTOR_LOCK:
                    self._closing = False

    def shutdown(self, wait=True):
        with _EXECUTOR_LOCK:
            executors = tuple(self.executors.values())
            self.executors.clear()
        for executor in executors:
            executor.shutdown(wait)


def _executor_registry(owner):
    registry = getattr(owner, "_eltdx_callback_executors", None)
    if registry is not None:
        return registry
    try:
        weakref.ref(owner)
        registry = _ExecutorRegistry()
        setattr(owner, "_eltdx_callback_executors", registry)
    except (AttributeError, TypeError):
        return None
    weakref.finalize(owner, registry.shutdown, False)
    close = getattr(owner, "close", None)
    if getattr(close, "__self__", None) is owner:
        try:
            original_close = weakref.WeakMethod(close)
        except TypeError:
            return registry

        def close_with_executors(*arguments, **keywords):
            return registry.close(original_close(), arguments, keywords)

        try:
            owner.close = close_with_executors
        except (AttributeError, TypeError):
            pass
    return registry


def register_domain_close(owner, callback):
    try:
        reference = weakref.WeakMethod(callback)
    except TypeError:
        return
    with _EXECUTOR_LOCK:
        registry = _executor_registry(owner)
        if registry is not None and reference not in registry.closers:
            registry.closers.append(reference)


@contextmanager
def batch_executor(owner, workers, factory=ThreadPoolExecutor, *, capacity=None, channel="default"):
    if factory is not _DEFAULT_EXECUTOR:
        with factory(max_workers=workers) as executor:
            yield executor
        return
    capacity = pool_capacity(owner) if capacity is None else capacity
    with _EXECUTOR_LOCK:
        registry = _executor_registry(owner)
        if registry is not None:
            if registry._closing:
                raise ConnectionClosedError("callback executor is closing")
            executor = registry.executors.get(channel)
            if executor is None:
                executor = _SharedExecutor(capacity)
                registry.executors[channel] = executor
    if registry is None:
        with factory(max_workers=workers) as executor:
            yield executor
        return
    if getattr(_WORKER_CONTEXT, "executor", None) is executor:
        yield _InlineExecutor()
        return
    lease = _BatchExecutor(executor, workers)
    try:
        yield lease
    finally:
        lease.finish()


def pool_capacity(transport, default=1):
    capacity = getattr(transport, "pool_size", default)
    if isinstance(capacity, bool) or not isinstance(capacity, int) or capacity <= 0:
        return default
    return capacity


def client_workers(client):
    return pool_capacity(client_transport(client))


def client_transport(client):
    transport = getattr(client, "transport", None)
    if transport is None:
        transport = getattr(client, "_transport", None)
    return transport


def f10_workers(client):
    f10 = getattr(client, "f10", None)
    if f10 is None:
        return client_workers(client)
    capacity = getattr(f10, "max_concurrency", 1)
    if isinstance(capacity, bool) or not isinstance(capacity, int) or capacity <= 0:
        return 1
    return capacity


def rolling_results(executor, items, query, size=None, stop_on=None):
    if not callable(getattr(executor, "submit", None)):
        if size is None:
            yield from zip(items, executor.map(query, items))
        else:
            for start in range(0, len(items), size):
                chunk = items[start : start + size]
                yield from zip(chunk, executor.map(query, chunk))
        return
    capacity = pool_capacity(executor, getattr(executor, "_max_workers", 1))
    workers = capacity if size is None else min(size, capacity)
    indexed = iter(enumerate(items))
    pending = {}
    completed = {}
    next_result = 0
    exhausted = False
    try:
        while pending or not exhausted:
            while len(pending) < workers and not exhausted:
                try:
                    index, item = next(indexed)
                except StopIteration:
                    exhausted = True
                    break
                pending[executor.submit(query, item)] = (index, item)
            if not pending:
                break
            finished, _ = wait(pending, return_when=FIRST_COMPLETED)
            for future in finished:
                index, item = pending.pop(future)
                completed[index] = (item, future)
                if future.cancelled() or future.exception() is not None:
                    exhausted = True
                elif stop_on is not None and stop_on(future.result()):
                    exhausted = True
            while next_result in completed:
                item, future = completed.pop(next_result)
                yield item, future.result()
                next_result += 1
    finally:
        for future in pending:
            future.cancel()


def map_batches(executor, items, query, size=None):
    return dict(rolling_results(executor, items, query, size))


def map_money_flow(executor, codes, query, size, block_type, batch_type):
    blocks = []
    responses = rolling_results(
        executor, codes, query, size,
        stop_on=lambda response: not isinstance(response, (block_type, batch_type)),
    )
    try:
        for _, response in responses:
            if isinstance(response, block_type):
                blocks.append(response)
            elif isinstance(response, batch_type):
                blocks.extend(response.blocks)
            else:
                return True, response
    finally:
        responses.close()
    return False, blocks


def call_results(client, jobs, optional=False, workers=None):
    channel = "default" if workers is None else "f10"
    workers = client_workers(client) if workers is None else workers

    def invoke(job):
        callback, arguments, keywords = job
        try:
            return callback(*arguments, **keywords)
        except Exception:
            if not optional:
                raise
            return None

    if workers <= 1:
        for job in jobs:
            yield invoke(job)
        return
    with batch_executor(client_transport(client), min(workers, len(jobs) or 1),
                        ThreadPoolExecutor, capacity=workers, channel=channel) as executor:
        responses = rolling_results(executor, jobs, invoke, workers)
        try:
            for _, response in responses:
                yield response
        finally:
            responses.close()
