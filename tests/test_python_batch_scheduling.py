from concurrent.futures import CancelledError, Future, ThreadPoolExecutor
import gc
from threading import Event, Lock
from types import SimpleNamespace
import weakref

import pytest

from eltdx.api._scheduling import batch_executor, call_results, map_batches, map_money_flow, rolling_results
from eltdx.api.bars import BarApi
from eltdx.api.minutes import MinuteApi
from eltdx.api.money_flow import MoneyFlowApi, _EmptyFailover
from eltdx.exceptions import ConnectionClosedError
from eltdx.models import MoneyFlowBatch, MoneyFlowBlock


class Transport:
    def __init__(self, pool_size=2, handler=None):
        self.pool_size = pool_size
        self.handler = handler
        self.closes = 0

    def execute(self, command, payload):
        if self.handler is not None:
            return self.handler(payload)
        return payload["code"]

    def close(self):
        self.closes += 1


def test_rolling_replenishes_after_any_completion_and_returns_input_order():
    release = Event()
    advanced = Event()

    def query(item):
        if item == 0:
            assert release.wait(5)
        if item == 2:
            advanced.set()
        return item

    with ThreadPoolExecutor(max_workers=2) as executor:
        with ThreadPoolExecutor(max_workers=1) as caller:
            response = caller.submit(map_batches, executor, list(range(6)), query, 2)
            try:
                assert advanced.wait(3)
            finally:
                release.set()
            assert list(response.result(timeout=5).items()) == [(index, index) for index in range(6)]


def test_rolling_bounds_initial_submission():
    release = Event()
    filled = Event()
    submissions = []

    class Executor(ThreadPoolExecutor):
        def submit(self, query, item):
            submissions.append(item)
            if len(submissions) == 3:
                filled.set()
            return super().submit(query, item)

    def query(item):
        assert release.wait(5)
        return item

    with Executor(max_workers=3) as executor:
        with ThreadPoolExecutor(max_workers=1) as caller:
            response = caller.submit(map_batches, executor, list(range(100)), query, 3)
            try:
                assert filled.wait(3)
                assert submissions == [0, 1, 2]
            finally:
                release.set()
            assert len(response.result(timeout=5)) == 100


def test_rolling_retains_last_duplicate_value_after_out_of_order_completion():
    first_started = Event()
    last_finished = Event()
    first, last = object(), object()
    occurrences = 0
    lock = Lock()

    def query(code):
        nonlocal occurrences
        if code == "other":
            assert first_started.wait(3)
            return code
        with lock:
            occurrences += 1
            position = occurrences
        if position == 1:
            first_started.set()
            assert last_finished.wait(3)
            return first
        last_finished.set()
        return last

    with ThreadPoolExecutor(max_workers=2) as executor:
        result = map_batches(executor, ["same", "other", "same"], query, 2)
    assert list(result) == ["same", "other"]
    assert result["same"] is last


@pytest.mark.parametrize("failure", [ValueError("original"), KeyboardInterrupt()])
def test_rolling_preserves_original_exception(failure):
    def query(item):
        raise failure

    with ThreadPoolExecutor(max_workers=1) as executor:
        with pytest.raises(type(failure)) as actual:
            map_batches(executor, [0, 1], query, 1)
    assert actual.value is failure


def test_public_batches_share_bounded_transport_workers_and_close_them():
    filled = Event()
    release = Event()
    lock = Lock()
    active = 0
    peak = 0
    identities = set()

    def query(payload):
        nonlocal active, peak
        from threading import get_ident

        with lock:
            active += 1
            peak = max(peak, active)
            identities.add(get_ident())
            if active == 2:
                filled.set()
        try:
            assert release.wait(5)
            return payload["code"]
        finally:
            with lock:
                active -= 1

    transport = Transport(handler=query)
    bars = BarApi(transport)
    minutes = MinuteApi(transport)
    codes = ["sh600001", "sh600002", "sh600003"]
    try:
        with ThreadPoolExecutor(max_workers=3) as callers:
            responses = [callers.submit(bars.get, codes), callers.submit(minutes.today, codes),
                         callers.submit(bars.get, codes)]
            try:
                assert filled.wait(3)
                assert peak == 2
            finally:
                release.set()
            assert all(response.result(timeout=5) == dict(zip(codes, codes)) for response in responses)
        executor = transport._eltdx_callback_executors.executors["default"]
        assert bars.get(codes) == dict(zip(codes, codes))
        assert transport._eltdx_callback_executors.executors["default"] is executor
        assert len(identities) == 2
        threads = tuple(executor._executor._threads)
    finally:
        transport.close()
    assert transport.closes == 1
    assert transport._eltdx_callback_executors.executors == {}
    assert all(not thread.is_alive() for thread in threads)


def test_shared_nested_callbacks_finish_within_the_same_worker_bound():
    transport = Transport()
    client = SimpleNamespace(transport=transport)

    def nested(value):
        jobs = [(lambda item: item, (value,), {}) for _ in range(3)]
        return tuple(call_results(client, jobs))

    try:
        jobs = [(nested, (index,), {}) for index in range(4)]
        assert list(call_results(client, jobs)) == [(index,) * 3 for index in range(4)]
        shared = transport._eltdx_callback_executors.executors["default"]
        assert len(shared._executor._threads) <= 2
    finally:
        transport.close()


def test_default_workers_are_released_when_transport_is_collected():
    transport = Transport()
    with batch_executor(transport, 2) as executor:
        assert map_batches(executor, [0, 1], lambda item: item, 2) == {0: 0, 1: 1}
    shared = transport._eltdx_callback_executors.executors["default"]
    threads = tuple(shared._executor._threads)
    reference = weakref.ref(transport)
    del transport
    gc.collect()
    assert reference() is None
    for thread in threads:
        thread.join(timeout=3)
    assert all(not thread.is_alive() for thread in threads)


def test_money_flow_custom_return_stops_default_executor_submission(monkeypatch):
    transport = Transport(pool_size=1)
    api = MoneyFlowApi(transport)
    custom = object()
    calls = []
    monkeypatch.setattr(api, "_single", lambda code, **kwargs: calls.append(code) or custom)
    try:
        assert api.daily(["sh600001", "sh600002"]) is custom
        assert calls == ["sh600001"]
    finally:
        transport.close()


@pytest.mark.parametrize("capacity,batch_size,expected", [(2, 99, 2), (8, 2, 2), (True, 9, 1)])
def test_minute_explicit_batch_size_is_bounded(monkeypatch, capacity, batch_size, expected):
    from eltdx.api import minutes

    workers = []

    class Executor:
        def __init__(self, *, max_workers):
            workers.append(max_workers)

        def __enter__(self):
            return self

        def __exit__(self, *arguments):
            pass

        def map(self, query, codes):
            return map(query, codes)

    monkeypatch.setattr(minutes, "ThreadPoolExecutor", Executor)
    api = MinuteApi(Transport(pool_size=capacity))
    codes = ["sh600001", "sh600002", "sh600003"]
    assert api.today(codes, batch_size=batch_size) == dict(zip(codes, codes))
    assert workers == [expected]


@pytest.mark.parametrize("pool_size,f10_capacity,batch_size,expected",
                         [(1, 3, 75, 3), (12, 2, 75, 2), (1, None, 75, 4), (8, 4, 2, 2)])
def test_history_uses_independent_f10_capacity(pool_size, f10_capacity, batch_size, expected):
    entered = Event()
    release = Event()
    lock = Lock()
    active = 0
    peak = 0

    def params(*arguments):
        nonlocal active, peak
        with lock:
            active += 1
            peak = max(peak, active)
            if active == expected:
                entered.set()
        try:
            assert release.wait(5)
            return SimpleNamespace(rows=({"N001": arguments[2]},))
        finally:
            with lock:
                active -= 1

    f10 = SimpleNamespace(params=params)
    if f10_capacity is not None:
        f10.max_concurrency = f10_capacity
    def factory():
        return f10
    transport = Transport(pool_size=pool_size)
    api = MoneyFlowApi(transport, f10_factory=factory)
    codes = [f"sh{600000 + index}" for index in range(6)]
    try:
        with ThreadPoolExecutor(max_workers=1) as caller:
            response = caller.submit(api.history, codes, batch_size=batch_size)
            try:
                assert entered.wait(3)
                assert peak == expected
            finally:
                release.set()
            assert list(response.result(timeout=5)) == codes
        assert peak == expected
    finally:
        transport.close()


def test_rolling_iterator_close_preserves_completed_values():
    with ThreadPoolExecutor(max_workers=1) as executor:
        responses = rolling_results(executor, [0, 1], lambda value: value, 1)
        assert next(responses) == (0, 0)
        responses.close()


@pytest.mark.parametrize("domain", ["dedicated", "preferred", "probe", "auction"])
def test_client_close_signals_active_domains_before_joining_callbacks(domain):
    from eltdx.client import TdxClient

    entered = Event()
    stopped = Event()
    failure = ConnectionClosedError("domain closed")
    empty = MoneyFlowBatch(())

    class BlockingTransport(Transport):
        def execute(self, command, payload):
            entered.set()
            assert stopped.wait(5)
            if domain == "probe":
                return empty
            raise failure

        def close(self):
            super().close()
            stopped.set()

    main = Transport(pool_size=1, handler=lambda payload: empty)
    selected = BlockingTransport(pool_size=1)
    client = TdxClient(transport=main)
    if domain == "dedicated":
        client.money_flow._dedicated_transport = selected

        def factory(host=None):
            return selected

        client.money_flow._transport_factory = weakref.ref(factory)
    elif domain == "preferred":
        client.money_flow._preferred_transport = selected
        client.money_flow._preferred_host = "selected"
    elif domain == "probe":
        def factory(host=None):
            return selected if host is not None else main

        client.money_flow._transport_factory = weakref.ref(factory)
        client.money_flow._candidate_hosts = ("probe",)
    else:
        client.auctions._dedicated_transport = selected

        def factory():
            return selected

        client.auctions._transport_factory = weakref.ref(factory)

    def request():
        if domain != "auction":
            return client.money_flow.daily(["sh600001"])
        jobs = [(client.auctions.series, ("sh600001",), {})]
        with batch_executor(main, 1) as executor:
            return map_batches(executor, jobs, lambda job: job[0](*job[1]), 1)

    with ThreadPoolExecutor(max_workers=2) as caller:
        response = caller.submit(request)
        try:
            assert entered.wait(3)
            closing = caller.submit(client.close)
            closing.result(timeout=3)
            assert stopped.is_set()
            if domain == "probe":
                assert response.result(timeout=3).blocks == ()
            else:
                with pytest.raises(ConnectionClosedError) as actual:
                    response.result(timeout=3)
                assert actual.value is failure
            assert selected.closes == 1
            assert main._eltdx_callback_executors.executors == {}
        finally:
            stopped.set()


def test_close_during_money_flow_factory_rejects_late_transport():
    entered = Event()
    release = Event()
    main = Transport(pool_size=1)
    created = Transport(pool_size=1)

    def factory():
        entered.set()
        assert release.wait(5)
        return created

    api = MoneyFlowApi(main, transport_factory=factory)
    with ThreadPoolExecutor(max_workers=1) as caller:
        response = caller.submit(api.daily, "sh600001")
        try:
            assert entered.wait(3)
            api.close()
        finally:
            release.set()
        with pytest.raises(ConnectionClosedError):
            response.result(timeout=3)
    assert created.closes == 1
    assert api._dedicated_transport is None
    main.close()


@pytest.mark.parametrize("failure", [ValueError("probe failure"), KeyboardInterrupt()])
def test_probe_unexpected_errors_close_unowned_transports(failure):
    main = Transport(pool_size=1, handler=lambda payload: MoneyFlowBatch(()))
    opened = []

    def fail(payload):
        raise failure

    def factory(host=None):
        if host is None:
            return main
        transport = Transport(handler=fail)
        opened.append(transport)
        return transport

    api = MoneyFlowApi(main, transport_factory=factory, candidate_hosts=("probe",))
    try:
        with pytest.raises(type(failure)) as actual:
            api.daily("sh600001")
        assert actual.value is failure
        assert len(opened) == 1 and opened[0].closes == 1
    finally:
        main.close()


@pytest.mark.parametrize("terminal", ["error", "cancelled", "custom"])
def test_out_of_order_terminal_response_stops_new_submissions(monkeypatch, terminal):
    from eltdx.api import _scheduling

    submissions = []
    ready = Event()
    first = Future()
    second = Future()
    custom = object()
    failure = ValueError("second failed")
    if terminal == "error":
        second.set_exception(failure)
    elif terminal == "cancelled":
        second.cancel()
        second.set_running_or_notify_cancel()
    else:
        second.set_result(custom)

    class Executor:
        _max_workers = 2

        def submit(self, query, item):
            submissions.append(item)
            assert len(submissions) <= 2
            return first if item == 0 else second

    original_wait = _scheduling.wait

    def watch_wait(pending, **keywords):
        finished, remaining = original_wait(pending, **keywords)
        if second in finished:
            ready.set()
        return finished, remaining

    def execute():
        if terminal == "custom":
            return map_money_flow(Executor(), list(range(20)), None, 2, MoneyFlowBlock, MoneyFlowBatch)
        return map_batches(Executor(), list(range(20)), None, 2)

    monkeypatch.setattr(_scheduling, "wait", watch_wait)
    with ThreadPoolExecutor(max_workers=1) as caller:
        response = caller.submit(execute)
        try:
            assert ready.wait(3)
            first.set_result(MoneyFlowBatch(()) if terminal == "custom" else 0)
            if terminal == "custom":
                assert response.result(timeout=3) == (True, custom)
            else:
                with pytest.raises(ValueError if terminal == "error" else CancelledError) as actual:
                    response.result(timeout=3)
                if terminal == "error":
                    assert actual.value is failure
            assert submissions == [0, 1]
        finally:
            if not first.done():
                first.set_result(0)


def test_out_of_order_failure_preserves_the_earliest_input_exception():
    first = Future()
    second = Future()
    earliest = RuntimeError("first")
    later = ValueError("second")
    second.set_exception(later)
    submitted = Event()

    class Executor:
        _max_workers = 2

        def submit(self, query, item):
            if item == 1:
                submitted.set()
                return second
            assert item == 0
            return first

    with ThreadPoolExecutor(max_workers=1) as caller:
        response = caller.submit(map_batches, Executor(), list(range(10)), None, 2)
        try:
            assert submitted.wait(3)
        finally:
            first.set_exception(earliest)
        with pytest.raises(RuntimeError) as actual:
            response.result(timeout=3)
    assert actual.value is earliest


@pytest.mark.parametrize("native", [False, True])
def test_money_flow_probes_overlap_without_holding_shared_locks(native):
    entered = Event()
    release = Event()
    lock = Lock()
    active = 0
    state = _EmptyFailover(6)
    main = Transport()
    probes = []

    def assert_unlocked():
        assert state.lock.acquire(blocking=False)
        state.lock.release()
        assert api._transport_lock.acquire(blocking=False)
        api._transport_lock.release()

    def factory(host=None):
        assert_unlocked()
        transport = Transport()
        probes.append(transport)
        return transport

    def query(transport, code, include_raw):
        nonlocal active
        assert_unlocked()
        with lock:
            active += 1
            if active == 2:
                entered.set()
        assert release.wait(5)
        return None

    api = MoneyFlowApi(main, transport_factory=factory, candidate_hosts=("first", "second"),
                       native_services=native)
    api._query = query
    with ThreadPoolExecutor(max_workers=2) as callers:
        responses = [callers.submit(api._recover_empty, code, include_raw=False, failover=state)
                     for code in ("sh600001", "sh600002")]
        try:
            assert entered.wait(3)
        finally:
            release.set()
        assert all(response.result(timeout=3) is None for response in responses)
    assert state.probes_left == 2
    assert len(probes) == 4 and all(transport.closes == 1 for transport in probes)
    main.close()


def test_concurrent_money_flow_recovery_keeps_per_code_and_batch_budgets():
    lock = Lock()
    counts = {}
    probes = []
    main = Transport(pool_size=4, handler=lambda payload: MoneyFlowBatch(()))

    def query(payload):
        with lock:
            code = payload["code"]
            counts[code] = counts.get(code, 0) + 1
        return MoneyFlowBatch(())

    def factory(host=None):
        if host is None:
            return main
        transport = Transport(pool_size=4, handler=query)
        with lock:
            probes.append(transport)
        return transport

    api = MoneyFlowApi(main, transport_factory=factory, candidate_hosts=tuple(str(index) for index in range(8)))
    try:
        result = api.daily([f"sh{600000 + index}" for index in range(30)])
        assert result.blocks == ()
        assert sum(counts.values()) == len(probes) == 24
        assert max(counts.values()) <= 3
        assert all(transport.closes == 1 for transport in probes)
    finally:
        main.close()


def test_transport_close_rejects_new_batches_until_workers_have_stopped():
    closing = Event()
    release = Event()

    class ClosingTransport(Transport):
        def close(self):
            closing.set()
            assert release.wait(5)
            super().close()

    transport = ClosingTransport()
    with batch_executor(transport, 2) as executor:
        assert map_batches(executor, [0, 1], lambda value: value, 2) == {0: 0, 1: 1}
    with ThreadPoolExecutor(max_workers=1) as caller:
        stopped = caller.submit(transport.close)
        try:
            assert closing.wait(3)
            with pytest.raises(ConnectionClosedError):
                with batch_executor(transport, 1):
                    pytest.fail("closing transport admitted a batch")
        finally:
            release.set()
        stopped.result(timeout=3)
    assert transport._eltdx_callback_executors.executors == {}
