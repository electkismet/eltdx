from __future__ import annotations

import _thread
from collections import Counter
from threading import Event, Lock, Thread
import time

import pytest

from eltdx.api.corporate import CorporateApi
from eltdx.api.money_flow import MoneyFlowApi
from eltdx.api.trades import TradeApi
from eltdx.client import TdxClient
from eltdx.exceptions import ConnectionClosedError, MissingCodesWarning
from eltdx.models import MoneyFlowBatch
from eltdx.transport import PooledSocketTransport, SocketTransport
from eltdx.transport.native import native_module

from loopback_support import ScriptedServer, answer_handshake, read_request, response_bytes
from test_native_bar_bridge import RecordedTransport, _delisted_payload, _ordinary_payload
from test_native_corporate_domain_bridge import _capital, _finance
from test_native_minute_bridge import _directory, _minute_payload, _parse as _parse_minute
from test_native_money_flow_domain_bridge import _block, _parse as _parse_flow
from test_native_quote_domain_bridge import _legacy_record
from test_native_trade_domain_bridge import RecordedBulkTrades, RecordedTrades, _payload


CODES = [f"sh{number}" for number in (600_001, 600_002)]
TRADE_METHODS = (
    "today", "history", "today_batch", "history_batch",
    "all_today", "all_history", "all_today_batch", "all_history_batch",
    "opening_match_today", "opening_match_history",
)


class _EngineCalls:
    def __init__(self, engine):
        self.engine = engine
        self.batches = []
        self.singles = Counter()

    def sdk_batch(self, kind, command, payloads, **options):
        self.batches.append((kind, command, payloads, options))
        return self.engine.sdk_batch(kind, command, payloads, **options)

    def __getattr__(self, name):
        if name.startswith("sdk_"):
            self.singles[name] += 1
        return getattr(self.engine, name)


def _transport(transport_type, host, *, size=1, timeout=1):
    options = dict(timeout=timeout, heartbeat_interval=None)
    if transport_type is PooledSocketTransport:
        options["pool_size"] = size
    transport = transport_type([host], **options)
    calls = _EngineCalls(transport._native())
    transport._engine = calls
    return transport, calls


def _handler(reply):
    def serve(connection):
        answer_handshake(connection)
        while True:
            try:
                message_id, command, body = read_request(connection)
            except EOFError:
                return
            connection.sendall(response_bytes(message_id, command, reply(command, body)))
    return serve


@pytest.fixture
def no_python_batch(monkeypatch):
    def unexpected(*arguments, **keywords):
        pytest.fail("built-in batch queried through Python callbacks")

    monkeypatch.setattr(native_module(), "map_batches", unexpected)
    monkeypatch.setattr(native_module(), "map_money_flow", unexpected)


def _trade_query(api, method, codes, raw):
    options = dict(include_raw=raw)
    if method.startswith(("all_", "opening_")):
        options.update(page_size=1, max_pages=3)
    else:
        options.update(start=0, count=1)
    if "history" in method:
        return getattr(api, method)(codes, "2026-09-11", **options)
    return getattr(api, method)(codes, **options)


@pytest.mark.parametrize("transport_type", [SocketTransport, PooledSocketTransport])
@pytest.mark.parametrize("raw", [False, True])
@pytest.mark.parametrize("method", TRADE_METHODS)
def test_trade_lists_enter_native_once_and_match_single_results(transport_type, raw, method, no_python_batch):
    historical = "history" in method
    pages = {0: _payload([(565, 1000, 1, 1, 2, 0)], historical=historical),
             1: _payload(historical=historical)}
    reference = RecordedBulkTrades(pages) if method.endswith("_batch") else RecordedTrades(pages)
    expected = {code: _trade_query(TradeApi(reference), method, code, raw) for code in CODES}
    observed = []

    def reply(command, body):
        assert command == (0x0FC6 if historical else 0x0FC5)
        offset = 12 if historical else 8
        start = int.from_bytes(body[offset:offset + 2], "little")
        observed.append(start)
        return pages[start]

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(transport_type, server.host)
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            actual = _trade_query(client.trades, method, [CODES[0], CODES[1], CODES[0]], raw)
            assert list(actual) == CODES
            assert actual == expected
            assert len(calls.batches) == 1
            assert calls.batches[0][0] == ("trade_read" if method.startswith(("all_", "opening_")) else "trades")
            assert not calls.singles
            assert len(observed) == (4 if method.startswith("all_") else 2)
        finally:
            client.close()
        assert server.wait_for_handlers(1)


@pytest.mark.parametrize("transport_type", [SocketTransport, PooledSocketTransport])
@pytest.mark.parametrize("raw", [False, True])
@pytest.mark.parametrize("collect", [False, True])
@pytest.mark.parametrize("delisted", [False, True])
def test_bar_lists_enter_native_once_preserving_pagination_and_raw(transport_type, raw, collect, delisted, no_python_batch):
    from eltdx.api.bars import BarApi
    from eltdx.api.delisted_bars import DelistedBarApi

    data = _delisted_payload() if delisted else _ordinary_payload([(9, 30)])
    length = 20 if delisted else 1
    pages = {0: data, length: b"\x00\x00"}
    api_type = DelistedBarApi if delisted else BarApi
    codes = [f"sz{number:06d}" for number in (38, 39)] if delisted else CODES
    options = dict(include_raw=raw, all_pages=collect, max_pages=3)
    if not delisted:
        options.update(period="5m", bar_time="end")
    expected = {code: api_type(RecordedTransport(pages)).get(code, **options) for code in codes}

    def reply(command, body):
        assert command == (0x052B if delisted else 0x052D)
        field = 8 if delisted else 12
        return pages[int.from_bytes(body[field:field + 2], "little")]

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(transport_type, server.host)
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            api = client.delisted_bars if delisted else client.bars
            assert api.get(codes, **options) == expected
            assert len(calls.batches) == 1 and calls.batches[0][0] == "bars"
            assert not calls.singles
        finally:
            client.close()
        assert server.wait_for_handlers(1)


@pytest.mark.parametrize("transport_type", [SocketTransport, PooledSocketTransport])
@pytest.mark.parametrize("method", ["today", "history", "recent"])
@pytest.mark.parametrize("raw", [False, True])
def test_minute_lists_enter_native_once_with_shared_precision(transport_type, method, raw, no_python_batch):
    directory = b"\x02\x00" + b"".join(_directory(3, code)[2:] for code in CODES)
    data = _minute_payload(method)
    command = {"today": 0x0537, "history": 0x0FB4, "recent": 0x0FEB}[method]
    _parse_minute(0x044D, directory, dict(market="sh", start=0, limit=1600))
    options = dict(include_raw=raw)
    if method != "today":
        options["trading_date"] = "2026-11-17"
    expected = {code: _parse_minute(command, data, dict(options, code=code)) for code in CODES}
    observed = []

    def reply(kind, body):
        observed.append(kind)
        if kind == 0x044D:
            start = int.from_bytes(body[2:6], "little")
            assert start in (0, 2)
            return directory if start == 0 else b"\x00\x00"
        assert kind == command
        return data

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(transport_type, server.host)
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            assert getattr(client.minutes, method)(CODES, **options) == expected
            assert client._decimal_cache == dict.fromkeys(CODES, 3)
            assert len(calls.batches) == 1 and calls.batches[0][0] == "minutes"
            assert calls.singles == {"sdk_security_pages": 1}
            assert observed == [0x044D, 0x044D, command, command]
        finally:
            client.close()
        assert server.wait_for_handlers(1)


def test_market_directory_uses_one_native_batch_and_keeps_market_order(no_python_batch):
    codes = ["sz" + f"{1:06d}", CODES[0], "bj" + str(920_001)]

    def reply(command, body):
        assert command == 0x044D
        market = int.from_bytes(body[:2], "little")
        start = int.from_bytes(body[2:6], "little")
        return _directory(2, codes[market]) if start == 0 else b"\x00\x00"

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host)
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            assert [row.full_code for row in client.codes.all_markets()] == [codes[1], codes[0], codes[2]]
            assert client._decimal_cache == dict.fromkeys(codes, 2)
            assert len(calls.batches) == 1 and calls.batches[0][0] == "security_pages"
            assert not calls.singles
        finally:
            client.close()
        assert server.wait_for_handlers(1)


def test_suspended_scan_uses_one_native_batch_for_all_quote_chunks(no_python_batch):
    codes = [f"sh{600001 + index}" for index in range(81)]
    directory = len(codes).to_bytes(2, "little") + b"".join(
        _directory(2, code)[2:] for code in codes
    )
    quoted = []

    def reply(command, body):
        if command == 0x044D:
            return directory if int.from_bytes(body[2:6], "little") == 0 else b"\x00\x00"
        assert command == 0x053E
        start = len(quoted)
        chunk = codes[start:start + 80]
        quoted.extend(chunk)
        records = b"".join(
            _legacy_record(code, status=0x20 if index % 2 == 0 else 0)
            for index, code in enumerate(chunk, start=start)
        )
        return b"\x05\x00" + len(chunk).to_bytes(2, "little") + records

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host)
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            assert client.codes.latest_suspended("sh") == codes[::2]
            assert quoted == codes
            assert len(calls.batches) == 1 and calls.batches[0][0] == "quotes"
            assert len(calls.batches[0][2]) == 2
            assert calls.singles == {"sdk_security_pages": 1}
        finally:
            client.close()
        assert server.wait_for_handlers(1)


@pytest.mark.parametrize("raw", [False, True])
def test_money_flow_lists_preserve_repeated_occurrences_with_one_native_batch(raw, no_python_batch):
    def reply(command, body):
        assert command == 0x0FFC
        return _block(body[2:8].decode("ascii"))

    codes = [CODES[0], CODES[1], CODES[0]]
    expected = MoneyFlowBatch(tuple(_parse_flow(_block(code[2:]), raw).blocks[0] for code in codes))
    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host)
        api = MoneyFlowApi(transport, native_services=True)
        try:
            assert api.daily(codes, include_raw=raw) == expected
            assert len(calls.batches) == 1 and calls.batches[0][0] == "money_flow"
            assert len(calls.batches[0][2]) == 3
            assert not calls.singles
        finally:
            api.close()
            transport.close()
        assert server.wait_for_handlers(1)


@pytest.mark.parametrize("raw", [False, True])
def test_capital_native_batch_keeps_partial_prefix_recovery(raw, no_python_batch):
    observed = []

    def reply(command, body):
        assert command == 0x000F
        count = int.from_bytes(body[:2], "little")
        code = body[3:9].decode("ascii")
        observed.append((count, code))
        return _capital(code)

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host)
        api = CorporateApi(transport, native_services=True)
        try:
            response = api.capital_changes(CODES, include_raw=raw)
            assert [block.full_code for block in response.blocks] == CODES
            assert len(response.raw_payloads) == (2 if raw else 0)
            assert observed == [(2, "600001"), (1, "600002")]
            assert len(calls.batches) == 1 and calls.batches[0][0] == "capital_collect"
            assert not calls.singles
        finally:
            transport.close()
        assert server.wait_for_handlers(1)


def test_finance_native_batch_keeps_missing_recovery_warning_and_aggregate_raw(no_python_batch):
    def reply(command, body):
        assert command == 0x0010
        return b"\x00\x00" if body[3:9] == b"600002" else _finance()

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host)
        api = CorporateApi(transport, native_services=True)
        try:
            with pytest.warns(MissingCodesWarning, match=CODES[1]):
                response = api.finance_batch(CODES, on_missing="skip", include_raw=True)
            assert [record.full_code for record in response.records] == CODES[:1]
            assert response.raw_payload == b""
            assert len(calls.batches) == 1 and calls.batches[0][0] == "finance_collect"
            assert not calls.singles
        finally:
            transport.close()
        assert server.wait_for_handlers(1)


def test_native_batch_rolls_past_slow_first_item_and_preserves_order(no_python_batch):
    release = Event()
    first_started = Event()
    lock = Lock()
    active = 0
    maximum = 0
    data = _payload([(570, 1000, 1, 1, 0, 0)])
    codes = [f"sh{600001 + index}" for index in range(8)]

    def reply(command, body):
        nonlocal active, maximum
        assert command == 0x0FC5
        code = body[2:8].decode("ascii")
        with lock:
            active += 1
            maximum = max(maximum, active)
        try:
            if code == "600001":
                first_started.set()
                assert release.wait(1)
            if code == "600002":
                assert first_started.wait(1)
            if code == "600003":
                release.set()
            return data
        finally:
            with lock:
                active -= 1

    with ScriptedServer([_handler(reply), _handler(reply)]) as server:
        transport, calls = _transport(PooledSocketTransport, server.host, size=2)
        api = TradeApi(transport, native_services=True)
        try:
            for _ in range(2):
                results = api.today(codes, count=1, batch_size=20)
                assert list(results) == codes
                assert all(page.count == 1 for page in results.values())
            assert release.is_set() and maximum == 2
            assert server.accepted_count == 2
            assert len(calls.batches) == 2 and not calls.singles
        finally:
            release.set()
            transport.close()
        assert server.wait_for_handlers(2)


def test_native_batch_retains_per_request_timeout(no_python_batch):
    delay = 0.06
    data = _payload([(570, 1000, 1, 1, 0, 0)])

    def reply(command, body):
        assert command == 0x0FC5
        time.sleep(delay)
        return data

    with ScriptedServer([_handler(reply)]) as server:
        transport, calls = _transport(SocketTransport, server.host, timeout=0.18)
        api = TradeApi(transport, native_services=True)
        try:
            started = time.monotonic()
            results = api.today([f"sh{600001 + index}" for index in range(5)], count=1)
            assert len(results) == 5 and time.monotonic() - started > 0.18
            assert len(calls.batches) == 1
        finally:
            transport.close()
        assert server.wait_for_handlers(1)


def test_native_batch_interrupt_waits_for_requests_to_retire(no_python_batch):
    requested = Event()

    def handler(connection):
        answer_handshake(connection)
        _, command, _ = read_request(connection)
        assert command == 0x0FC5
        requested.set()
        assert connection.recv(1) == b""

    with ScriptedServer([handler]) as server:
        transport, calls = _transport(SocketTransport, server.host, timeout=1)
        api = TradeApi(transport, native_services=True)

        def interrupt():
            if requested.wait(1):
                _thread.interrupt_main()

        worker = Thread(target=interrupt, daemon=True)
        worker.start()
        try:
            with pytest.raises(KeyboardInterrupt):
                api.today(CODES, count=1)
            assert len(calls.batches) == 1 and not calls.singles
        finally:
            transport.close()
            worker.join(timeout=1)
        assert server.wait_for_handlers(1)


def test_close_cancels_active_native_batch_and_does_not_admit_more_items(no_python_batch):
    requested = Event()
    lock = Lock()
    observed = []
    failures = []

    def handler(connection):
        answer_handshake(connection)
        _, command, body = read_request(connection)
        assert command == 0x0FC5
        with lock:
            observed.append(body)
            if len(observed) == 2:
                requested.set()
        assert connection.recv(1) == b""

    with ScriptedServer([handler, handler]) as server:
        transport, calls = _transport(PooledSocketTransport, server.host, size=2, timeout=2)
        api = TradeApi(transport, native_services=True)

        def close():
            try:
                assert requested.wait(1)
                transport.close()
            except BaseException as error:
                failures.append(error)

        worker = Thread(target=close, daemon=True)
        worker.start()
        try:
            with pytest.raises(ConnectionClosedError):
                api.today([f"sh{600001 + index}" for index in range(8)], count=1)
        finally:
            worker.join(timeout=2)
            transport.close()
        assert not worker.is_alive() and not failures
        assert len(observed) == 2
        assert len(calls.batches) == 1 and not calls.singles
        assert server.wait_for_handlers(2)
