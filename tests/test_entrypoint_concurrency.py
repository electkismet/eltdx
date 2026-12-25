import asyncio
import threading
from concurrent.futures import ThreadPoolExecutor
from types import SimpleNamespace

import pytest

from eltdx import mcp as mcp_module
from eltdx.http_server import GatewayBusyError, _BlockingCalls, _QuoteHub, create_app


async def _wait_until(predicate):
    async def wait():
        while not predicate():
            await asyncio.sleep(0.001)

    await asyncio.wait_for(wait(), timeout=2)


def test_cancelled_request_retains_admission_and_control_can_release_worker():
    entered = threading.Event()
    release = threading.Event()

    def work():
        entered.set()
        assert release.wait(timeout=2)

    async def exercise():
        asyncio.get_running_loop().set_default_executor(
            ThreadPoolExecutor(max_workers=1)
        )
        calls = _BlockingCalls(1)
        hub = _QuoteHub(SimpleNamespace())
        worker = asyncio.create_task(calls.run(work))
        try:
            await _wait_until(entered.is_set)
            worker.cancel()
            with pytest.raises(asyncio.CancelledError):
                await worker
            with pytest.raises(GatewayBusyError):
                await calls.run(lambda: None)
            shutdown = asyncio.create_task(calls.close())
            await asyncio.sleep(0)
            assert not shutdown.done()
            await asyncio.wait_for(hub._worker(release.set), timeout=1)
            await asyncio.wait_for(shutdown, timeout=1)
        finally:
            release.set()
            await calls.close()
            await hub.close()

    asyncio.run(exercise())


def test_http_admission_rejects_before_offload_and_health_remains_available(
    monkeypatch,
):
    pytest.importorskip("fastapi")
    from starlette.testclient import TestClient

    entered = threading.Event()
    release = threading.Event()
    invocations = []
    offloads = []
    original_to_thread = asyncio.to_thread

    async def to_thread(function, *args, **kwargs):
        offloads.append(function)
        return await original_to_thread(function, *args, **kwargs)

    monkeypatch.setattr(asyncio, "to_thread", to_thread)

    def ping():
        invocations.append(threading.get_ident())
        entered.set()
        assert release.wait(timeout=2)
        return "pong"

    app = create_app(client=SimpleNamespace(ping=ping), max_concurrent_requests=1)
    with TestClient(app) as client, ThreadPoolExecutor(max_workers=1) as executor:
        first = executor.submit(client.post, "/rpc", json={"id": 1, "method": "ping"})
        try:
            assert entered.wait(timeout=1)
            response = client.post("/rpc", json={"id": 2, "method": "ping"})
            assert response.status_code == 503
            assert response.json()["id"] == 2
            assert response.json()["error"]["type"] == "GatewayBusyError"
            assert client.get("/health").status_code == 200
            assert client.get("/methods").status_code == 200
            assert len(invocations) == 1
            assert len(offloads) == 1
        finally:
            release.set()
        assert first.result(timeout=1).json()["result"] == "pong"
        assert client.post("/rpc", json={"method": "ping"}).status_code == 200


def test_http_and_websocket_share_admission():
    pytest.importorskip("fastapi")
    from starlette.testclient import TestClient

    entered = threading.Event()
    release = threading.Event()

    def ping():
        entered.set()
        assert release.wait(timeout=2)
        return "pong"

    app = create_app(client=SimpleNamespace(ping=ping), max_concurrent_requests=1)
    with TestClient(app) as client:
        with client.websocket_connect("/ws") as websocket:
            websocket.send_json({"id": 1, "method": "ping"})
            try:
                assert entered.wait(timeout=1)
                response = client.post("/rpc", json={"id": 2, "method": "ping"})
                assert response.status_code == 503
                assert client.get("/health").status_code == 200
            finally:
                release.set()
            assert websocket.receive_json()["result"] == "pong"


def test_mcp_admission_preserves_tool_schema_and_control_requests(monkeypatch):
    mcp_sdk = pytest.importorskip("mcp")
    if not hasattr(mcp_sdk, "Client"):
        pytest.skip("MCP SDK 2 is required")
    entered = threading.Event()
    release = threading.Event()

    def quote(self, codes: str, timeout: float = 8.0) -> list[dict[str, str]]:
        entered.set()
        assert release.wait(timeout=2)
        return [{"code": codes}]

    monkeypatch.setattr(mcp_module._McpTools, "quote", quote)

    async def exercise():
        async with mcp_sdk.Client(
            mcp_module.create_mcp_server(max_concurrent_requests=1)
        ) as client:
            first = asyncio.create_task(
                client.call_tool("eltdx_quote", {"codes": "sz000001"})
            )
            try:
                await _wait_until(entered.is_set)
                second = await client.call_tool("eltdx_quote", {"codes": "sh600000"})
                assert second.is_error
                index = await client.call_tool("eltdx_docs_index", {})
                assert not index.is_error
                assert index.structured_content["MCP"] == "eltdx://docs/mcp"
                tools = await client.list_tools()
                quote_tool = next(
                    tool for tool in tools.tools if tool.name == "eltdx_quote"
                )
                assert set(quote_tool.input_schema["properties"]) == {
                    "codes",
                    "timeout",
                }
                assert quote_tool.output_schema is not None
            finally:
                release.set()
            assert not (await first).is_error

    asyncio.run(exercise())


@pytest.mark.parametrize("phase", ["connect", "operation"])
def test_macro_timeout_closes_connection_and_confirms_worker_exit(monkeypatch, phase):
    from eltdx.ex import mac_client

    closed = threading.Event()
    instances = []
    workers = []

    class Client:
        def __init__(self, *args):
            instances.append(self)

        def connect(self):
            workers.append(threading.current_thread())
            if phase == "connect":
                assert closed.wait(timeout=2)

        def close(self):
            closed.set()

    def operation(client):
        assert closed.wait(timeout=2)
        return {}

    monkeypatch.setattr(mac_client, "MacExClient", Client)
    with pytest.raises(TimeoutError, match="timed out"):
        mcp_module._run_macro(operation, timeout=0.05, lifetime=0.01, name="macro_test")
    assert len(instances) == 1
    assert closed.is_set()
    assert len(workers) == 1
    assert not workers[0].daemon
    assert not workers[0].is_alive()


def test_macro_connection_failure_is_preserved_and_closed(monkeypatch):
    from eltdx.ex import mac_client

    closed = []

    class Client:
        def __init__(self, *args):
            pass

        def connect(self):
            raise ValueError("connect failed")

        def close(self):
            closed.append(True)

    monkeypatch.setattr(mac_client, "MacExClient", Client)
    with pytest.raises(ValueError, match="connect failed"):
        mcp_module.macro_indicators(timeout=0.1)
    assert closed == [True]


def test_macro_history_errors_are_reported(monkeypatch):
    from eltdx.ex import mac_client

    closed = []

    class Client:
        def __init__(self, *args):
            pass

        def connect(self):
            pass

        def close(self):
            closed.append(True)

        def macro_quotes(self, codes):
            return [SimpleNamespace(code=codes[0], name="GDP", fields={})]

        def macro_kline(self, *args):
            raise ValueError("history failed")

    monkeypatch.setattr(mac_client, "MacExClient", Client)
    with pytest.raises(ValueError, match="history failed"):
        mcp_module.macro_data("GDP", history=True, timeout=0.1)
    assert closed == [True]


def test_macro_mcp_cancellation_confirms_worker_cleanup(monkeypatch):
    from eltdx.ex import mac_client

    entered = threading.Event()
    closed = threading.Event()
    workers = []

    class Client:
        def __init__(self, *args):
            pass

        def connect(self):
            pass

        def close(self):
            closed.set()

        def macro_indicators(self):
            workers.append(threading.current_thread())
            entered.set()
            assert closed.wait(timeout=2)
            return []

    monkeypatch.setattr(mac_client, "MacExClient", Client)

    async def exercise():
        calls = _BlockingCalls(1)
        request = asyncio.create_task(calls.run(mcp_module.macro_indicators, timeout=1))
        await _wait_until(entered.is_set)
        request.cancel()
        with pytest.raises(asyncio.CancelledError):
            await request
        await asyncio.wait_for(calls.close(), timeout=1)
        assert closed.is_set()
        assert not workers[0].is_alive()

    asyncio.run(exercise())


def test_macro_operation_and_cleanup_failures_are_reported(monkeypatch):
    from eltdx.ex import mac_client

    class Client:
        def __init__(self, *args):
            pass

        def connect(self):
            raise ValueError("connect failed")

        def close(self):
            raise OSError("close failed")

    monkeypatch.setattr(mac_client, "MacExClient", Client)
    with pytest.raises(RuntimeError, match="connect failed.*cleanup failed") as failure:
        mcp_module.macro_indicators(timeout=0.1)
    assert isinstance(failure.value.__cause__, OSError)


@pytest.mark.parametrize("maximum", [0, -1, True, 1.5])
def test_invalid_request_admission_is_rejected(maximum):
    with pytest.raises(ValueError, match="positive integer"):
        _BlockingCalls(maximum)
