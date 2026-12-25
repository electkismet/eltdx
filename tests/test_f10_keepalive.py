from __future__ import annotations

import base64
import select
import shutil
import socket
import ssl
import subprocess
import weakref
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from queue import Empty, Queue
from threading import Event, Lock, Thread
from urllib.request import Request

import pytest

from eltdx import F10Client
from eltdx.exceptions import ProtocolError, TransportError


_RAW = b'{"ErrorCode":0,"ResultSets":[],"Extra":{"value":1}}'


def _reply(handler, data=_RAW, *, status=200, headers=None):
    handler.send_response(status)
    handler.send_header("Content-Length", str(len(data)))
    for name, value in (headers or {}).items():
        handler.send_header(name, value)
    handler.end_headers()
    handler.wfile.write(data)
    handler.wfile.flush()


@pytest.fixture
def network(monkeypatch):
    for name in ("http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"):
        monkeypatch.delenv(name, raising=False)
    monkeypatch.setenv("no_proxy", "*")
    monkeypatch.setenv("NO_PROXY", "*")
    servers = []
    clients = []

    class Server(ThreadingHTTPServer):
        daemon_threads = False

        def __init__(self, responder, context):
            self.requests = Queue()
            self.accepted = Queue()
            self.connections = []
            self.accept_count = 0
            self.lock = Lock()
            self.responder = responder or _reply
            super().__init__(("127.0.0.1", 0), Handler)
            if context is not None:
                self.socket = context.wrap_socket(self.socket, server_side=True)
            scheme = "http" if context is None else "https"
            self.url = f"{scheme}://127.0.0.1:{self.server_port}/TQLEX"

        def get_request(self):
            connection, address = super().get_request()
            with self.lock:
                self.accept_count += 1
                self.connections.append(connection)
            self.accepted.put(connection)
            return connection, address

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_POST(self):
            self.request_body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
            self.server.requests.put((
                self.command, self.path, dict(self.headers), self.request_body
            ))
            self.server.responder(self)

        do_GET = do_POST
        do_CONNECT = do_POST

        def handle(self):
            try:
                super().handle()
            except (OSError, ValueError):
                pass

        def log_message(self, *args):
            pass

    def create_server(responder=None, *, context=None):
        server = Server(responder, context)
        thread = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01})
        thread.start()
        servers.append((server, thread))
        return server

    def create_client(server, **options):
        options.setdefault("base_url", server.url)
        options.setdefault("timeout", 1)
        client = F10Client(**options)
        clients.append(client)
        return client

    yield create_server, create_client

    for client in clients:
        client.close()
    for server, thread in reversed(servers):
        server.shutdown()
        for connection in server.connections:
            try:
                connection.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            connection.close()
        server.server_close()
        thread.join(timeout=2)
        assert not thread.is_alive()


@pytest.fixture
def tls_contexts(tmp_path):
    openssl = shutil.which("openssl")
    if openssl is None:
        pytest.skip("openssl is required to create a local test certificate")
    configuration = tmp_path / "openssl.cnf"
    certificate = tmp_path / "certificate.pem"
    private_key = tmp_path / "private-key.pem"
    configuration.write_text(
        "[req]\ndistinguished_name=dn\nx509_extensions=ext\nprompt=no\n"
        "[dn]\nCN=localhost\n[ext]\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n"
    )
    subprocess.run(
        [openssl, "req", "-x509", "-newkey", "rsa:2048", "-nodes",
         "-days", "1", "-keyout", str(private_key), "-out", str(certificate),
         "-config", str(configuration)],
        check=True, capture_output=True, timeout=10,
    )
    server_context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server_context.load_cert_chain(certificate, private_key)
    return server_context, lambda: ssl.create_default_context(cafile=str(certificate))


@pytest.mark.parametrize("prefer_ipv4", [False, True])
def test_sequential_requests_reuse_connection_and_preserve_raw_headers(network, prefer_ipv4):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, prefer_ipv4=prefer_ipv4, headers={"X-F10-Test": "custom"})
    for _ in range(3):
        result = client.params("CWServ.test", "中文")
        assert result.ok
        assert result.raw == {"ErrorCode": 0, "ResultSets": [], "Extra": {"value": 1}}
    assert server.accept_count == 1
    assert len(client._http_pool._idle) == 1
    for _ in range(3):
        method, path, headers, body = server.requests.get(timeout=1)
        assert method == "POST"
        assert path == "/TQLEX?Entry=CWServ.test"
        assert headers["Host"] == f"127.0.0.1:{server.server_port}"
        assert headers["Content-Type"] == "application/json"
        assert headers["Accept"] == "application/json"
        assert headers["User-Agent"] == "eltdx/1.0"
        assert headers["X-F10-Test"] == "custom"
        assert headers.get("Connection", "").lower() != "close"
        assert body == '{"Params":["中文"]}'.encode()
        assert int(headers["Content-Length"]) == len(body)


@pytest.mark.parametrize("maximum", [None, 1, 2])
def test_pool_capacity_bounds_accepts_and_wakes_waiters(network, maximum):
    create_server, create_client = network
    release = Event()

    def responder(handler):
        assert release.wait(2)
        _reply(handler)

    server = create_server(responder)
    client = create_client(server, **({} if maximum is None else {"max_concurrency": maximum}))
    capacity = 4 if maximum is None else maximum
    started = Queue()

    def request():
        started.put(True)
        return client.params("CWServ.test")

    with ThreadPoolExecutor(max_workers=capacity + 1) as executor:
        pending = [executor.submit(request) for _ in range(capacity + 1)]
        try:
            for _ in range(capacity + 1):
                started.get(timeout=1)
            for _ in range(capacity):
                server.requests.get(timeout=1)
            with pytest.raises(Empty):
                server.requests.get(timeout=0.05)
            assert server.accept_count == capacity
            assert len(client._http_pool._connections) == capacity
        finally:
            release.set()
        assert all(future.result(timeout=2).ok for future in pending)
    assert server.accept_count == capacity


@pytest.mark.parametrize("maximum", [1, 2])
def test_origins_are_isolated_and_idle_connections_are_bounded(network, maximum):
    create_server, create_client = network
    first, second = create_server(), create_server()
    client = create_client(first, max_concurrency=maximum)
    assert client.params("CWServ.test").ok
    client.base_url = second.url
    assert client.params("CWServ.test").ok
    client.base_url = first.url
    assert client.params("CWServ.test").ok
    assert first.accept_count == (2 if maximum == 1 else 1)
    assert second.accept_count == 1
    assert len(client._http_pool._connections) <= maximum


def test_address_policy_isolated_and_reused_socket_timeout_updated(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, max_concurrency=2)
    assert client.params("CWServ.test").ok
    original = next(iter(client._http_pool._idle))
    client.prefer_ipv4 = False
    assert client.params("CWServ.test").ok
    client.prefer_ipv4 = True
    client.timeout = 0.4
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2
    assert original.http.sock.gettimeout() == 0.4


@pytest.mark.parametrize("prefer_ipv4", [False, True])
def test_dynamic_open_hook_can_be_replaced_and_restored_after_reuse(network, monkeypatch, prefer_ipv4):
    from eltdx.f10 import client as module

    create_server, create_client = network
    server = create_server()
    client = create_client(server, prefer_ipv4=prefer_ipv4)
    assert client.params("CWServ.test").ok
    hook_name = "open_ipv4_first" if prefer_ipv4 else "urlopen"
    original = getattr(module, hook_name)
    calls = []

    def hook(request, *, timeout):
        calls.append((request, timeout))
        return BytesIO(_RAW)

    monkeypatch.setattr(module, hook_name, hook)
    assert client.params("CWServ.test").ok
    assert len(calls) == 1
    assert calls[0][1] == client.timeout
    monkeypatch.setattr(module, hook_name, original)
    assert client.params("CWServ.test").ok
    assert server.accept_count == 1
    assert server.requests.qsize() == 2


@pytest.mark.parametrize("failure", [
    "close", "eof", "truncated", "timeout", "headers_timeout", "disconnect",
    "bad_status", "http_error", "invalid_json", "non_object", "chunked", "bad_chunk",
])
def test_response_framing_failures_and_post_are_not_retried(network, failure):
    create_server, create_client = network
    release = Event()
    handled = []

    def responder(handler):
        handled.append(True)
        if len(handled) > 1:
            _reply(handler)
        elif failure == "close":
            _reply(handler, headers={"Connection": "close"})
        elif failure == "eof":
            handler.send_response(200)
            handler.end_headers()
            handler.wfile.write(_RAW)
            handler.wfile.flush()
            handler.close_connection = True
        elif failure == "truncated":
            handler.send_response(200)
            handler.send_header("Content-Length", str(len(_RAW) + 10))
            handler.end_headers()
            handler.wfile.write(_RAW)
            handler.close_connection = True
        elif failure in {"timeout", "headers_timeout"}:
            if failure == "timeout":
                handler.send_response(200)
                handler.send_header("Content-Length", str(len(_RAW)))
                handler.end_headers()
                handler.wfile.flush()
            assert release.wait(2)
            handler.close_connection = True
        elif failure == "disconnect":
            handler.close_connection = True
        elif failure == "bad_status":
            handler.wfile.write(b"invalid status\r\n\r\n")
            handler.close_connection = True
        elif failure == "http_error":
            _reply(handler, status=503)
        elif failure == "invalid_json":
            _reply(handler, b"{")
        elif failure == "non_object":
            _reply(handler, b"[]")
        else:
            handler.send_response(200)
            handler.send_header("Transfer-Encoding", "chunked")
            handler.end_headers()
            if failure == "chunked":
                handler.wfile.write(f"{len(_RAW):x}\r\n".encode() + _RAW + b"\r\n0\r\nX-End: yes\r\n\r\n")
            else:
                handler.wfile.write(b"invalid chunk\r\n")
                handler.close_connection = True
            handler.wfile.flush()

    server = create_server(responder)
    client = create_client(server, timeout=0.1 if "timeout" in failure else 1, max_concurrency=1)
    try:
        if failure in {"close", "eof", "chunked"}:
            assert client.params("CWServ.test").ok
        else:
            exception = ProtocolError if failure in {"invalid_json", "non_object"} else TransportError
            with pytest.raises(exception) as captured:
                client.params("CWServ.test")
            if "timeout" in failure:
                assert "timed out" in str(captured.value)
            if failure == "http_error":
                assert "HTTP error 503" in str(captured.value)
        assert len(handled) == 1
    finally:
        release.set()
    assert client.params("CWServ.test").ok
    assert len(handled) == 2
    reused = failure in {"invalid_json", "non_object", "chunked"}
    assert server.accept_count == (1 if reused else 2)


def test_explicit_connection_close_prevents_reuse(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, headers={"Connection": "close"})
    assert client.params("CWServ.test").ok
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2
    assert not client._http_pool._connections


@pytest.mark.parametrize("stale", ["eof", "idle_expiry"])
def test_stale_idle_connection_reconnected_before_sending(network, monkeypatch, stale):
    from eltdx.f10 import _pool

    create_server, create_client = network
    server = create_server()
    client = create_client(server)
    assert client.params("CWServ.test").ok
    if stale == "eof":
        accepted = server.accepted.get(timeout=1)
        accepted.shutdown(socket.SHUT_RDWR)
        connection = next(iter(client._http_pool._idle))
        assert select.select([connection.http.sock], [], [], 1)[0]
    else:
        monkeypatch.setattr(_pool, "_IDLE_TIMEOUT", -1)
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2
    assert server.requests.qsize() == 2


def test_partial_read_keeps_connection_checked_out_and_close_discards(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, max_concurrency=1)
    response = client._http_pool.open(
        Request(server.url), timeout=1, prefer_ipv4=True
    )
    assert response.read(1) == _RAW[:1]
    assert not client._http_pool._idle
    response.close()
    assert not client._http_pool._connections
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2


def test_completed_bounded_reads_return_connection_to_pool(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, max_concurrency=1)
    with client._http_pool.open(Request(server.url), timeout=1, prefer_ipv4=True) as response:
        assert response.read(1) == _RAW[:1]
        assert not client._http_pool._idle
        assert response.read(len(_RAW) - 1) == _RAW[1:]
        assert len(client._http_pool._idle) == 1
    assert client.params("CWServ.test").ok
    assert server.accept_count == 1


def test_late_stale_failure_is_not_replayed(network, monkeypatch):
    from eltdx.f10._pool import _Connection

    create_server, create_client = network
    server = create_server()
    client = create_client(server)
    assert client.params("CWServ.test").ok
    server.accepted.get(timeout=1).shutdown(socket.SHUT_RDWR)
    connection = next(iter(client._http_pool._idle))
    assert select.select([connection.http.sock], [], [], 1)[0]
    monkeypatch.setattr(_Connection, "usable", lambda self: True)
    with pytest.raises(TransportError):
        client.params("CWServ.test")
    assert server.accept_count == 1
    assert server.requests.qsize() == 1
    assert not client._http_pool._connections
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2


def test_discarded_client_closes_pool_without_reference_cycle(network):
    create_server, _ = network
    server = create_server()
    client = F10Client(base_url=server.url, timeout=1)
    assert client.params("CWServ.test").ok
    pool = weakref.ref(client._http_pool)
    sock = next(iter(client._http_pool._idle)).http.sock
    del client
    assert pool() is None
    assert sock.fileno() == -1


@pytest.mark.parametrize("connection_header", ["keep-alive, Close", "repeated"])
def test_connection_close_tokens_and_repeated_headers_discard(network, connection_header):
    create_server, create_client = network

    def responder(handler):
        handler.send_response(200)
        handler.send_header("Content-Length", str(len(_RAW)))
        if connection_header == "repeated":
            handler.send_header("Connection", "keep-alive")
            handler.send_header("Connection", "close")
        else:
            handler.send_header("Connection", connection_header)
        handler.end_headers()
        handler.wfile.write(_RAW)

    server = create_server(responder)
    client = create_client(server)
    assert client.params("CWServ.test").ok
    assert not client._http_pool._connections
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2


@pytest.mark.parametrize("maximum", [1, 2])
@pytest.mark.parametrize("phase", ["headers", "body", "eof"])
def test_close_cancels_active_and_waiting_requests(network, phase, maximum):
    create_server, create_client = network
    entered = Queue()
    release = Event()
    started = Queue()

    def responder(handler):
        if phase != "headers":
            handler.send_response(200)
            if phase == "body":
                handler.send_header("Content-Length", str(len(_RAW)))
            handler.end_headers()
            handler.wfile.flush()
        entered.put(True)
        assert release.wait(2)
        handler.close_connection = True

    server = create_server(responder)
    client = create_client(server, timeout=5, max_concurrency=maximum)

    def request():
        started.put(True)
        return client.params("CWServ.test")

    with ThreadPoolExecutor(max_workers=maximum + 2) as executor:
        pending = [executor.submit(request) for _ in range(maximum + 2)]
        try:
            for _ in range(maximum):
                entered.get(timeout=1)
            for _ in range(maximum + 2):
                started.get(timeout=1)
            client.close()
            client.close()
            for future in pending:
                with pytest.raises(TransportError, match="closed"):
                    future.result(timeout=1)
        finally:
            release.set()
    assert not client._http_pool._connections
    assert server.accept_count == maximum
    with pytest.raises(TransportError, match="closed"):
        client.params("CWServ.test")


def test_context_manager_closes_idle_and_requires_new_client(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server)
    with client as entered:
        assert entered is client
        assert client.params("CWServ.test").ok
        connection = next(iter(client._http_pool._idle))
        sock = connection.http.sock
    assert sock.fileno() == -1
    with pytest.raises(TransportError, match="closed"):
        client.__enter__()
    with create_client(server) as reopened:
        assert reopened.params("CWServ.test").ok
    assert server.accept_count == 2


@pytest.mark.parametrize("status", [301, 302, 303, 307, 308])
def test_redirect_preserves_urllib_post_semantics(network, status):
    create_server, create_client = network

    def responder(handler):
        if handler.command == "POST":
            _reply(handler, b"redirect", status=status, headers={"Location": "/result"})
        else:
            _reply(handler)

    server = create_server(responder)
    client = create_client(server, max_concurrency=1)
    if status in {307, 308}:
        with pytest.raises(TransportError, match=f"HTTP error {status}"):
            client.params("CWServ.test")
        assert server.requests.qsize() == 1
    else:
        assert client.params("CWServ.test").ok
        first = server.requests.get(timeout=1)
        second = server.requests.get(timeout=1)
        assert first[0] == "POST"
        assert second[:2] == ("GET", "/result")
        assert second[3] == b""
        assert "Content-Type" not in second[2]
        assert len(client._http_pool._idle) == 1
    assert server.accept_count == 1


def test_cross_origin_redirect_has_distinct_connections(network):
    create_server, create_client = network
    target = create_server()

    def responder(handler):
        _reply(handler, b"redirect", status=302, headers={"Location": target.url})

    origin = create_server(responder)
    client = create_client(origin, max_concurrency=1)
    assert client.params("CWServ.test").ok
    assert origin.accept_count == target.accept_count == 1
    assert target.requests.get(timeout=1)[0] == "GET"


def test_proxy_origin_auth_and_environment_changes_are_isolated(network, monkeypatch):
    create_server, create_client = network
    first, second = create_server(), create_server()
    monkeypatch.setenv("no_proxy", "")
    monkeypatch.setenv("NO_PROXY", "")
    monkeypatch.setenv("http_proxy", f"http://one:secret@127.0.0.1:{first.server_port}")
    client = create_client(first, base_url="http://upstream.invalid:7615/TQLEX")
    assert client.params("CWServ.test").ok
    assert client.params("CWServ.test").ok
    assert first.accept_count == 1
    method, path, headers, _ = first.requests.get(timeout=1)
    assert method == "POST"
    assert path == "http://upstream.invalid:7615/TQLEX?Entry=CWServ.test"
    assert headers["Host"] == "upstream.invalid:7615"
    assert headers["Proxy-Authorization"] == "Basic " + base64.b64encode(b"one:secret").decode()
    client.base_url = "http://another.invalid:7615/TQLEX"
    assert client.params("CWServ.test").ok
    assert first.accept_count == 2
    monkeypatch.setenv("http_proxy", f"http://two:secret@127.0.0.1:{first.server_port}")
    assert client.params("CWServ.test").ok
    assert first.accept_count == 3
    monkeypatch.setenv("http_proxy", f"http://127.0.0.1:{second.server_port}")
    assert client.params("CWServ.test").ok
    assert second.accept_count == 1
    client.base_url = first.url
    monkeypatch.setenv("no_proxy", "*")
    monkeypatch.setenv("NO_PROXY", "*")
    assert client.params("CWServ.test").ok
    assert first.accept_count == 4
    assert second.requests.qsize() == 1


@pytest.mark.parametrize("prefer_ipv4", [False, True])
def test_https_reuses_verified_connections_and_isolates_tls_contexts(network, tls_contexts, prefer_ipv4):
    create_server, create_client = network
    server_context, trust = tls_contexts
    server = create_server(context=server_context)
    client = create_client(server, max_concurrency=2, prefer_ipv4=prefer_ipv4)
    first_context = trust()
    assert first_context.check_hostname
    assert first_context.verify_mode == ssl.CERT_REQUIRED
    client._http_pool._context = first_context
    assert client.params("CWServ.test").ok
    assert client.params("CWServ.test").ok
    assert server.accept_count == 1
    client._http_pool._context = trust()
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2
    client._http_pool._context = first_context
    assert client.params("CWServ.test").ok
    assert server.accept_count == 2


def test_https_rejects_untrusted_certificate(network, tls_contexts):
    create_server, create_client = network
    server_context, _ = tls_contexts
    server = create_server(context=server_context)
    client = create_client(server)
    with pytest.raises(TransportError, match="CERTIFICATE_VERIFY_FAILED"):
        client.params("CWServ.test")
    assert not client._http_pool._connections


@pytest.mark.parametrize("hostname", ["localhost", "mismatch.invalid"])
def test_pooled_https_sends_sni_and_verifies_hostname(network, tls_contexts, monkeypatch, hostname):
    create_server, create_client = network
    server_context, trust = tls_contexts
    server_names = []
    server_context.set_servername_callback(
        lambda connection, server_name, context: server_names.append(server_name)
    )
    server = create_server(context=server_context)
    resolver = socket.getaddrinfo

    def resolve(host, *args, **kwargs):
        return resolver("127.0.0.1" if host == hostname else host, *args, **kwargs)

    monkeypatch.setattr(socket, "getaddrinfo", resolve)
    client = create_client(server, base_url=server.url.replace("127.0.0.1", hostname))
    client._http_pool._context = trust()
    if hostname == "localhost":
        assert client.params("CWServ.test").ok
    else:
        with pytest.raises(TransportError, match="Hostname mismatch"):
            client.params("CWServ.test")
        assert not client._http_pool._connections
    assert server_names == [hostname]


def test_https_proxy_connect_reused_and_auth_stays_on_tunnel(network, tls_contexts, monkeypatch):
    create_server, create_client = network
    server_context, trust = tls_contexts
    upstream = create_server(context=server_context)

    def tunnel(handler):
        assert handler.command == "CONNECT"
        with socket.create_connection(("127.0.0.1", upstream.server_port), timeout=1) as remote:
            handler.send_response(200)
            handler.end_headers()
            handler.wfile.flush()
            while True:
                readable, _, _ = select.select([handler.connection, remote], [], [], 2)
                if not readable:
                    break
                for source in readable:
                    data = source.recv(65536)
                    if not data:
                        handler.close_connection = True
                        return
                    destination = remote if source is handler.connection else handler.connection
                    destination.sendall(data)

    proxy_server = create_server(tunnel)
    monkeypatch.setenv("no_proxy", "")
    monkeypatch.setenv("NO_PROXY", "")
    monkeypatch.setenv("https_proxy", f"http://one:secret@127.0.0.1:{proxy_server.server_port}")
    client = create_client(upstream)
    client._http_pool._context = trust()
    assert client.params("CWServ.test").ok
    assert client.params("CWServ.test").ok
    assert proxy_server.accept_count == upstream.accept_count == 1
    method, path, headers, _ = proxy_server.requests.get(timeout=1)
    assert method == "CONNECT"
    assert path == f"127.0.0.1:{upstream.server_port}"
    assert "Proxy-Authorization" in headers
    assert proxy_server.requests.empty()
    for _ in range(2):
        assert "Proxy-Authorization" not in upstream.requests.get(timeout=1)[2]


def test_http_over_https_proxy_reuses_verified_proxy_connection(network, tls_contexts, monkeypatch):
    create_server, create_client = network
    server_context, trust = tls_contexts
    proxy_server = create_server(context=server_context)
    monkeypatch.setenv("no_proxy", "")
    monkeypatch.setenv("NO_PROXY", "")
    monkeypatch.setenv("http_proxy", proxy_server.url.removesuffix("/TQLEX"))
    client = create_client(proxy_server, base_url="http://upstream.invalid:7615/TQLEX")
    client._http_pool._context = trust()
    assert client.params("CWServ.test").ok
    assert client.params("CWServ.test").ok
    assert proxy_server.accept_count == 1
    for _ in range(2):
        assert proxy_server.requests.get(timeout=1)[1] == "http://upstream.invalid:7615/TQLEX?Entry=CWServ.test"


def test_failed_connect_tunnel_discards_connection(network, monkeypatch):
    create_server, create_client = network

    def responder(handler):
        _reply(handler, b"proxy denied", status=407)

    proxy_server = create_server(responder)
    monkeypatch.setenv("no_proxy", "")
    monkeypatch.setenv("NO_PROXY", "")
    monkeypatch.setenv("https_proxy", f"http://127.0.0.1:{proxy_server.server_port}")
    client = create_client(proxy_server, base_url="https://upstream.invalid/TQLEX")
    with pytest.raises(TransportError, match="Tunnel connection failed: 407"):
        client.params("CWServ.test")
    assert not client._http_pool._connections
    assert proxy_server.requests.qsize() == 1


def test_close_interrupts_connect_tunnel_wait(network, monkeypatch):
    create_server, create_client = network
    release = Event()

    def responder(handler):
        assert release.wait(2)
        handler.close_connection = True

    proxy_server = create_server(responder)
    monkeypatch.setenv("no_proxy", "")
    monkeypatch.setenv("NO_PROXY", "")
    monkeypatch.setenv("https_proxy", f"http://127.0.0.1:{proxy_server.server_port}")
    client = create_client(proxy_server, base_url="https://upstream.invalid/TQLEX", timeout=5)
    with ThreadPoolExecutor(max_workers=1) as executor:
        pending = executor.submit(client.params, "CWServ.test")
        try:
            assert proxy_server.requests.get(timeout=1)[0] == "CONNECT"
            client.close()
            with pytest.raises(TransportError, match="closed"):
                pending.result(timeout=1)
        finally:
            release.set()


def test_close_interrupts_tls_handshake(network):
    create_server, create_client = network
    server = create_server()
    client = create_client(server, base_url=server.url.replace("http:", "https:"), timeout=5)
    with ThreadPoolExecutor(max_workers=1) as executor:
        pending = executor.submit(client.params, "CWServ.test")
        server.accepted.get(timeout=1)
        client.close()
        with pytest.raises(TransportError, match="closed"):
            pending.result(timeout=1)
    assert not client._http_pool._connections


def test_close_during_dns_prevents_connect_after_resolution(network, monkeypatch):
    create_server, create_client = network
    server = create_server()
    client = create_client(server)
    entered = Event()
    release = Event()
    original = socket.getaddrinfo

    def resolver(*args, **kwargs):
        entered.set()
        assert release.wait(2)
        return original(*args, **kwargs)

    monkeypatch.setattr(socket, "getaddrinfo", resolver)
    with ThreadPoolExecutor(max_workers=1) as executor:
        pending = executor.submit(client.params, "CWServ.test")
        try:
            assert entered.wait(1)
            client.close()
        finally:
            release.set()
        with pytest.raises(TransportError, match="closed"):
            pending.result(timeout=1)
    assert server.accept_count == 0
    assert not client._http_pool._connections
