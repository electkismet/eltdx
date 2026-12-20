import queue
from dataclasses import dataclass

import pytest

from eltdx import TdxClient
from eltdx.http_server import create_app


def _fastapi_test_client():
    pytest.importorskip("fastapi")
    from starlette.testclient import TestClient

    return TestClient


def test_http_gateway_is_optional_and_exposes_health_and_methods() -> None:
    TestClient = _fastapi_test_client()
    with TestClient(create_app(client=TdxClient.in_memory())) as client:
        health = client.get("/health")
        assert health.status_code == 200
        assert health.json()["transports"] == ["http", "websocket"]

        methods = client.get("/methods")
        assert methods.status_code == 200
        assert "bars.get" in methods.json()["methods"]
        assert methods.json()["websocket_only"] == [
            "quotes.subscribe",
            "quotes.unsubscribe",
        ]


def test_http_gateway_maps_rpc_errors_to_json() -> None:
    TestClient = _fastapi_test_client()
    with TestClient(create_app(client=TdxClient.in_memory())) as client:
        response = client.post("/rpc", json={"id": 7, "method": "does.not.exist"})
        assert response.status_code == 404
        payload = response.json()
        assert payload["ok"] is False
        assert payload["id"] == 7
        assert payload["error"]["type"] == "GatewayMethodError"


def test_http_gateway_supports_websocket_request_response() -> None:
    TestClient = _fastapi_test_client()
    with TestClient(create_app(client=TdxClient.in_memory())) as client:
        with client.websocket_connect("/ws") as websocket:
            websocket.send_json({"id": "x", "method": "ping", "params": {}})
            response = websocket.receive_json()
            assert response["id"] == "x"
            assert response["ok"] is True


def test_http_gateway_rejects_malformed_rpc() -> None:
    TestClient = _fastapi_test_client()
    with TestClient(create_app(client=TdxClient.in_memory())) as client:
        response = client.post("/rpc", json={"id": 1})
        assert response.status_code == 400
        assert response.json()["ok"] is False


def test_websocket_quote_subscription_sends_initial_and_native_update() -> None:
    @dataclass(frozen=True)
    class Record:
        full_code: str
        last_price: float

    @dataclass(frozen=True)
    class Page:
        records: tuple[Record, ...]

    class Quotes:
        def __init__(self) -> None:
            self.pushes: queue.Queue[Page] = queue.Queue()
            self.subscriptions = []

        def subscribe(self, codes, callback):
            owner = self

            class Subscription:
                closed = False

                def activate(self):
                    return Page(tuple(Record(code, 1.0) for code in codes))

                def run_once(self, *, timeout):
                    try:
                        page = owner.pushes.get(timeout=timeout)
                    except queue.Empty:
                        return 0
                    for record in page.records:
                        if record.full_code in codes:
                            callback(record)
                    return len(page.records)

                def close(self):
                    self.closed = True

            subscription = Subscription()
            self.subscriptions.append(subscription)
            return subscription

    class Client:
        def __init__(self) -> None:
            self.quotes = Quotes()

    runtime_client = Client()
    TestClient = _fastapi_test_client()
    with TestClient(create_app(client=runtime_client)) as client:
        with client.websocket_connect("/ws") as websocket:
            websocket.send_json(
                {
                    "id": 1,
                    "method": "quotes.subscribe",
                    "params": {"codes": ["sz000001"]},
                }
            )
            response = websocket.receive_json()
            assert response["ok"] is True
            assert response["result"]["codes"] == ["sz000001"]
            subscription_id = response["result"]["subscription_id"]

            runtime_client.quotes.pushes.put(
                Page((Record("sz000001", 12.34), Record("sh600000", 9.87)))
            )
            event = websocket.receive_json()
            assert event == {
                "event": "quote",
                "subscription_id": subscription_id,
                "data": {"full_code": "sz000001", "last_price": 12.34},
            }

            websocket.send_json(
                {
                    "id": 2,
                    "method": "quotes.unsubscribe",
                    "params": {"subscription_id": subscription_id},
                }
            )
            response = websocket.receive_json()
            assert response["result"] == {
                "subscription_id": subscription_id,
                "removed": True,
            }
    assert runtime_client.quotes.subscriptions
    assert all(sub.closed for sub in runtime_client.quotes.subscriptions)


def test_quote_hub_shares_overlapping_subscriptions_and_restores_after_failure():
    import asyncio
    from types import SimpleNamespace

    from eltdx.http_server import _QuoteHub, _WebSocketSession

    @dataclass(frozen=True)
    class Record:
        full_code: str
        last_price: float = 12.34

    class Subscription:
        def __init__(self, codes, callback):
            self.codes = tuple(codes)
            self.callback = callback
            self.closed = False
            self.emit = False

        def activate(self):
            if 'sh600001' in self.codes:
                raise RuntimeError('activation failed')
            return SimpleNamespace(records=tuple(
                Record(code) for code in self.codes
            ))

        def run_once(self, *, timeout):
            if self.emit:
                self.emit = False
                self.callback(Record('sz000001'))
            return 0

        def close(self):
            self.closed = True

    class Quotes:
        def __init__(self):
            self.subscriptions = []

        def subscribe(self, codes, callback):
            subscription = Subscription(codes, callback)
            self.subscriptions.append(subscription)
            return subscription

    async def scenario():
        quotes = Quotes()
        hub = _QuoteHub(SimpleNamespace(quotes=quotes))
        first = _WebSocketSession(None)
        second = _WebSocketSession(None)
        first_id, _ = await hub.subscribe(first, ['sz000001'])
        second_id, _ = await hub.subscribe(second, ['sz000001'])
        assert len(quotes.subscriptions) == 1
        quotes.subscriptions[0].emit = True
        await asyncio.wait_for(first.ready.wait(), timeout=2)
        await asyncio.wait_for(second.ready.wait(), timeout=2)
        assert first.events[-1]['subscription_id'] == first_id
        assert second.events[-1]['subscription_id'] == second_id
        with pytest.raises(RuntimeError, match='activation failed'):
            await hub.subscribe(second, ['sh600001'])
        assert hub._active_codes == ('sz000001',)
        assert quotes.subscriptions[1].closed
        assert not quotes.subscriptions[-1].closed
        assert await hub.unsubscribe(first_id)
        assert not quotes.subscriptions[-1].closed
        await hub.remove_session(second)
        assert not await hub.unsubscribe(second_id)
        assert all(sub.closed for sub in quotes.subscriptions)
        await hub.close()

    asyncio.run(scenario())
