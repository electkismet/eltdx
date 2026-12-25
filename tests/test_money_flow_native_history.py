from __future__ import annotations

import _thread
import json
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from queue import Empty
from threading import Event, Lock, Thread, get_ident
from types import SimpleNamespace

import pytest

from eltdx.api import money_flow as module
from eltdx.client import TdxClient
from eltdx.exceptions import TransportError
from eltdx.f10 import client as f10_module
from eltdx.transport import SocketTransport
from eltdx.transport.native import native_module

from test_f10_keepalive import _reply, network as network


CODES = [f"sh{600_001 + index}" for index in range(10)]


def _raw(number, occurrence=1):
    return {
        "ErrorCode": 0,
        "ResultSets": [{
            "ColName": ["N001", "N002", "N003", "Occurrence"],
            "Content": [[3, number, "中文公司", occurrence],
                        [1, number, "中文公司", occurrence],
                        [3, number, "中文公司", occurrence]],
        }],
        "Unknown": {"value": "原样保留"},
    }


def _number(handler):
    return json.loads(handler.request_body)["Params"][1]


def _respond(handler, occurrence=1):
    payload = json.dumps(_raw(_number(handler), occurrence), ensure_ascii=False).encode()
    _reply(handler, payload)


@pytest.fixture
def history_client(network):
    create_server, create_f10 = network
    clients = []

    def create(responder=_respond, *, capacity=2):
        server = create_server(responder)
        f10 = create_f10(server, max_concurrency=capacity)
        client = TdxClient(transport=SocketTransport(["127.0.0.1:1"]), probe_hosts=False)
        client.f10.close()
        client.f10 = f10
        clients.append(client)
        return client, server

    yield create
    for client in clients:
        client.close()


@pytest.fixture
def no_python_history(monkeypatch):
    def unexpected(*arguments, **keywords):
        pytest.fail("built-in history batch entered a per-item Python business callback")

    monkeypatch.setattr(native_module(), "map_batches", unexpected)
    monkeypatch.setattr(native_module(), "money_flow_history", unexpected)


class _BatchCalls:
    def __init__(self, capacity):
        self.engine = native_module().NativeHistoryBatch(capacity)
        self.calls = []

    def run(self, *arguments):
        self.calls.append(arguments[1:7])
        return self.engine.run(*arguments)

    def close(self):
        self.engine.close()


@pytest.mark.parametrize("include_raw", [False, True])
@pytest.mark.parametrize("start,count", [(0, None), (1, 1), (99, None), (10**100, None)])
def test_history_batch_enters_native_once_preserving_window_duplicates_raw(
    history_client, no_python_history, start, count, include_raw,
):
    occurrences = Counter()

    def responder(handler):
        number = _number(handler)
        occurrences[number] += 1
        _respond(handler, occurrences[number])

    client, server = history_client(responder, capacity=1)
    calls = _BatchCalls(1)
    client.f10._native_history_batch = calls
    codes = [CODES[0], CODES[1], CODES[0]]
    actual = client.money_flow.history(
        codes, days=5, start=start, count=count, include_raw=include_raw, batch_size=10,
    )
    assert list(actual) == CODES[:2]
    assert len(calls.calls) == 1
    assert calls.calls[0] == (codes, 5, start, count, include_raw, 1)
    for code, result in actual.items():
        number = code[2:]
        occurrence = 2 if code == CODES[0] else 1
        raw = _raw(number, occurrence)
        rows = tuple(dict(zip(raw["ResultSets"][0]["ColName"], row))
                     for row in reversed(raw["ResultSets"][0]["Content"]))
        stop = None if count is None else start + count
        assert result.code == code and result.codes == (number,) and result.days == 5
        assert result.rows == rows[start:stop]
        expected = json.dumps(raw, ensure_ascii=False, separators=(",", ":")).encode()
        assert result.raw_payload == (expected if include_raw else b"")
    assert server.accept_count == 1
    for code in codes:
        method, path, _, body = server.requests.get(timeout=1)
        assert method == "POST" and path == "/TQLEX?Entry=CWServ.tdxf10_gg_sj"
        assert json.loads(body) == {"Params": ["zjlx_sj", code[2:], "5", code[2:]]}


def test_history_replenishes_after_any_completion_and_reuses_two_connections(
    history_client, no_python_history,
):
    release = Event()
    advanced = Event()

    def responder(handler):
        number = _number(handler)
        if number == CODES[0][2:]:
            assert release.wait(2)
        if number == CODES[2][2:]:
            advanced.set()
        _respond(handler)

    client, server = history_client(responder)
    with ThreadPoolExecutor(max_workers=1) as caller:
        pending = caller.submit(client.money_flow.history, CODES[:5], batch_size=50)
        try:
            assert advanced.wait(1)
        finally:
            release.set()
        assert list(pending.result(timeout=2)) == CODES[:5]
    assert server.accept_count == 2
    assert len(client.f10._http_pool._connections) == 2


def test_history_batches_and_scalar_requests_share_f10_capacity(
    history_client, no_python_history,
):
    release = Event()
    lock = Lock()
    active = 0
    peak = 0

    def responder(handler):
        nonlocal active, peak
        with lock:
            active += 1
            peak = max(peak, active)
        try:
            assert release.wait(2)
            _respond(handler)
        finally:
            with lock:
                active -= 1

    client, server = history_client(responder)
    with ThreadPoolExecutor(max_workers=3) as callers:
        pending = [callers.submit(client.money_flow.history, CODES[:4]),
                   callers.submit(client.money_flow.history, CODES[4:8]),
                   callers.submit(client.f10.params, module.F10_HISTORY_ENTRY,
                                  "zjlx_sj", CODES[8][2:], "60", CODES[8][2:])]
        try:
            for _ in range(2):
                server.requests.get(timeout=1)
            with pytest.raises(Empty):
                server.requests.get(timeout=0.05)
            assert server.accept_count == 2
        finally:
            release.set()
        assert all(future.result(timeout=2) for future in pending)
    assert peak == 2
    assert server.accept_count == 2
    assert client.f10._http_pool._requests == 0


def test_history_reuses_native_worker_across_calls(history_client, no_python_history, monkeypatch):
    client, _ = history_client(capacity=1)
    identities = set()
    parse = f10_module.parse_tqlex_response

    def recorded(*arguments):
        identities.add(get_ident())
        return parse(*arguments)

    monkeypatch.setattr(f10_module, "parse_tqlex_response", recorded)
    for _ in range(5):
        assert list(client.money_flow.history(CODES[:2])) == CODES[:2]
    assert len(identities) == 1
    assert get_ident() not in identities


def test_history_returns_earliest_input_failure_and_remains_usable(
    history_client, no_python_history,
):
    release = Event()
    later_failed = Event()

    def responder(handler):
        if _number(handler) == CODES[0][2:]:
            assert release.wait(2)
            _reply(handler, b"first", status=503)
        else:
            _reply(handler, b"second", status=500)
            later_failed.set()

    client, server = history_client(responder)
    with ThreadPoolExecutor(max_workers=1) as caller:
        pending = caller.submit(client.money_flow.history, CODES[:5])
        try:
            assert later_failed.wait(1)
        finally:
            release.set()
        with pytest.raises(TransportError, match="HTTP error 503"):
            pending.result(timeout=2)
    assert server.requests.qsize() == 2
    server.responder = _respond
    assert list(client.money_flow.history(CODES[:2])) == CODES[:2]
    assert client.f10._http_pool._requests == 0


def test_history_close_interrupts_active_work_and_prevents_further_submissions(
    history_client, no_python_history,
):
    release = Event()

    def responder(handler):
        assert release.wait(2)
        _respond(handler)

    client, server = history_client(responder)
    with ThreadPoolExecutor(max_workers=1) as caller:
        pending = caller.submit(client.money_flow.history, CODES)
        try:
            for _ in range(2):
                server.requests.get(timeout=1)
            client.f10.close()
            with pytest.raises(TransportError):
                pending.result(timeout=2)
            assert server.requests.empty()
            assert not client.f10._http_pool._connections
            assert client.f10._http_pool._requests == 0
            with pytest.raises(TransportError, match="closed"):
                client.money_flow.history(CODES[:2])
            client.f10.close()
        finally:
            release.set()


def test_history_keyboard_interrupt_waits_for_active_requests_and_keeps_pool(
    history_client, no_python_history,
):
    release = Event()

    def responder(handler):
        assert release.wait(2)
        _respond(handler)

    client, server = history_client(responder)

    def interrupt():
        for _ in range(2):
            server.requests.get(timeout=1)
        _thread.interrupt_main()
        release.wait(0.1)
        release.set()

    worker = Thread(target=interrupt)
    worker.start()
    try:
        with pytest.raises(KeyboardInterrupt):
            client.money_flow.history(CODES)
    finally:
        release.set()
        worker.join(timeout=2)
    assert not worker.is_alive()
    assert server.requests.empty()
    assert client.f10._http_pool._requests == 0
    server.responder = _respond
    assert list(client.money_flow.history(CODES[:2])) == CODES[:2]


@pytest.mark.parametrize("method", ["_single_history", "params", "call", "_post"])
def test_history_method_overrides_keep_compatibility_path(history_client, monkeypatch, method):
    client, _ = history_client()
    response = SimpleNamespace(rows=(), raw={})
    calls = []

    def override(*arguments, **keywords):
        calls.append(arguments)
        return response

    target = client.money_flow if method == "_single_history" else client.f10
    monkeypatch.setattr(target, method, override)
    result = client.money_flow.history(CODES[:2])
    assert list(result) == CODES[:2]
    assert len(calls) == 2
    assert client.f10._native_history_batch is None


def test_history_custom_factory_is_resolved_for_each_input(history_client):
    client, _ = history_client(capacity=1)
    calls = []

    def factory():
        calls.append(True)
        return client.f10

    api = module.MoneyFlowApi(client.transport, f10_factory=factory, native_services=True)
    assert list(api.history(CODES[:3])) == CODES[:3]
    assert len(calls) == 4
    assert client.f10._native_history_batch is None


def test_history_f10_list_hook_keeps_original_exception_and_compatibility(
    history_client, monkeypatch,
):
    client, _ = history_client()
    root = RuntimeError("custom F10 parameter list")

    def changed_list(values):
        raise root

    monkeypatch.setattr(f10_module, "list", changed_list, raising=False)
    for code in (CODES[0], CODES[:2]):
        with pytest.raises(RuntimeError) as actual:
            client.money_flow.history(code)
        assert actual.value is root
    assert client.f10._native_history_batch is None
