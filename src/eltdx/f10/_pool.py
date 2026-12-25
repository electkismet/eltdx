"""Bounded F10 connections behind urllib's request handlers."""

from __future__ import annotations

import select
import socket
from collections import OrderedDict
from http.client import HTTPConnection, HTTPException, HTTPSConnection
from threading import Condition, Lock
from time import monotonic
from urllib.error import URLError
from urllib.parse import urlsplit
from urllib.request import AbstractHTTPHandler, HTTPHandler, HTTPSHandler, build_opener
from weakref import proxy, ref

from eltdx.exceptions import TransportError

from ._http import _connect


_IDLE_TIMEOUT = 30.0


class _HTTPSConnection(HTTPSConnection):
    def connect(self):
        HTTPConnection.connect(self)
        server_hostname = self._tunnel_host or self.host
        self.sock = self._context.wrap_socket(
            self.sock, server_hostname=server_hostname, do_handshake_on_connect=False
        )
        self._register_socket(self.sock)
        self.sock.do_handshake()


class _Connection:
    def __init__(self, host, timeout, prefer_ipv4, context, tunnel_host, tunnel_headers):
        self._lock = Lock()
        self._closed = False
        self._socket = None
        connection_type = HTTPConnection if context is None else _HTTPSConnection
        options = {} if context is None else {"context": context}
        self.http = connection_type(host, timeout=timeout, **options)
        reference = ref(self)

        def register_socket(sock):
            connection = reference()
            if connection is None:
                sock.close()
                raise URLError("F10 client is closed")
            connection._register_socket(sock)

        def create_connection(address, timeout, source_address):
            return _connect(
                address, timeout, source_address, prefer_ipv4=prefer_ipv4,
                register_socket=register_socket,
            )

        self.http._create_connection = create_connection
        self.http._register_socket = register_socket
        if tunnel_host:
            self.http.set_tunnel(tunnel_host, headers=tunnel_headers)

    def _register_socket(self, sock):
        with self._lock:
            if self._closed:
                sock.close()
                raise URLError("F10 client is closed")
            self._socket = sock

    def usable(self):
        sock = self.http.sock
        if sock is None or self._closed:
            return False
        try:
            if hasattr(sock, "pending") and sock.pending():
                return False
            readable, _, exceptional = select.select([sock], [], [sock], 0)
            return not readable and not exceptional
        except (OSError, ValueError):
            return False

    def close(self):
        with self._lock:
            self._closed = True
            sock = self._socket
            self._socket = None
        if sock is not None:
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            sock.close()
        self.http.close()


class _Response:
    def __init__(self, pool, connection, response, reusable):
        self._pool = pool
        self._connection = connection
        self._response = response
        self._reusable = reusable

    def __getattr__(self, name):
        return getattr(self._response, name)

    def __enter__(self):
        return self

    def __exit__(self, *args):
        self.close()

    def read(self, amount=None):
        try:
            data = self._response.read(amount)
        except BaseException as exc:
            self._release(False)
            if isinstance(exc, Exception):
                self._pool.ensure_open()
            if isinstance(exc, (OSError, HTTPException)) and not isinstance(exc, TimeoutError):
                raise URLError(exc) from exc
            raise
        if self._response.isclosed():
            complete = self._response.length in (None, 0)
            self._release(self._reusable and complete)
        return data

    def _release(self, reusable):
        connection = self._connection
        if connection is not None:
            self._connection = None
            self._pool.release(connection, reusable)

    def close(self):
        self._release(False)
        self._response.close()

    def __del__(self):
        self.close()


class _HTTPHandler(HTTPHandler):
    def __init__(self, pool, prefer_ipv4):
        super().__init__()
        self._pool = proxy(pool)
        self._prefer_ipv4 = prefer_ipv4

    def http_open(self, request):
        return self._pool.do_open(request, self._prefer_ipv4)


class _HTTPSHandler(HTTPSHandler):
    def __init__(self, pool, prefer_ipv4):
        AbstractHTTPHandler.__init__(self)
        self._pool = proxy(pool)
        self._prefer_ipv4 = prefer_ipv4

    def https_open(self, request):
        return self._pool.do_open(request, self._prefer_ipv4, tls=True)


class _HTTPPool:
    def __init__(self, maximum):
        self._maximum = maximum
        self._condition = Condition()
        self._requests = 0
        self._closed = False
        self._connections = {}
        self._idle = OrderedDict()
        self._context = None

    def __enter__(self):
        with self._condition:
            while not self._closed and self._requests >= self._maximum:
                self._condition.wait()
            self.ensure_open()
            self._requests += 1
        return self

    def __exit__(self, *args):
        with self._condition:
            self._requests -= 1
            self._condition.notify_all()

    def ensure_open(self):
        if self._closed:
            raise TransportError("F10 client is closed")

    def open(self, request, *, timeout, prefer_ipv4):
        self.ensure_open()
        opener = build_opener(
            _HTTPHandler(self, prefer_ipv4), _HTTPSHandler(self, prefer_ipv4)
        )
        return opener.open(request, timeout=timeout)

    def _acquire(self, key, factory):
        while True:
            with self._condition:
                self.ensure_open()
                connection = None
                for candidate, (candidate_key, idle_since) in reversed(self._idle.items()):
                    if candidate_key == key:
                        connection = candidate
                        break
                if connection is not None:
                    del self._idle[connection]
                elif len(self._connections) < self._maximum:
                    connection = factory()
                    self._connections[connection] = key
                    return connection
                elif self._idle:
                    connection, _ = self._idle.popitem(last=False)
                    idle_since = float("-inf")
                else:
                    self._condition.wait()
                    continue
            if monotonic() - idle_since < _IDLE_TIMEOUT and connection.usable():
                return connection
            self.release(connection, False)

    def release(self, connection, reusable):
        with self._condition:
            if reusable and not self._closed and connection in self._connections:
                self._idle[connection] = (self._connections[connection], monotonic())
            else:
                connection.close()
                self._connections.pop(connection, None)
                self._idle.pop(connection, None)
            self._condition.notify_all()

    def do_open(self, request, prefer_ipv4, tls=False):
        if not request.host:
            raise URLError("no host given")
        headers = dict(request.unredirected_hdrs)
        headers.update({
            name: value for name, value in request.headers.items() if name not in headers
        })
        headers = {name.title(): value for name, value in headers.items()}
        tunnel_headers = {}
        if request._tunnel_host and "Proxy-Authorization" in headers:
            tunnel_headers["Proxy-Authorization"] = headers.pop("Proxy-Authorization")
        context = None
        if tls:
            with self._condition:
                self.ensure_open()
                if self._context is None:
                    self._context = HTTPSConnection(request.host)._context
                context = self._context
        origin = urlsplit(request.full_url)
        key = (
            origin.scheme, origin.hostname, origin.port or (443 if origin.scheme == "https" else 80),
            request.type, request.host, request.has_proxy(), request._tunnel_host,
            headers.get("Proxy-Authorization"), tunnel_headers.get("Proxy-Authorization"),
            context, prefer_ipv4,
        )
        connection = self._acquire(
            key, lambda: _Connection(
                request.host, request.timeout, prefer_ipv4, context,
                request._tunnel_host, tunnel_headers,
            ),
        )
        try:
            connection.http.timeout = request.timeout
            if connection.http.sock is not None:
                connection.http.sock.settimeout(request.timeout)
            try:
                connection.http.request(
                    request.get_method(), request.selector, request.data, headers,
                    encode_chunked=request.has_header("Transfer-encoding"),
                )
            except OSError as exc:
                raise URLError(exc) from exc
            try:
                response = connection.http.getresponse()
            except TimeoutError:
                raise
            except (OSError, HTTPException) as exc:
                raise URLError(exc) from exc
        except BaseException as exc:
            self.release(connection, False)
            if isinstance(exc, Exception):
                self.ensure_open()
            raise
        response.url = request.full_url
        response.msg = response.reason
        close_requested = "close" in {
            value.strip() for value in headers.get("Connection", "").lower().split(",")
        }
        close_received = "close" in {
            value.strip()
            for header in response.headers.get_all("Connection", [])
            for value in header.lower().split(",")
        }
        reusable = not response.will_close and not close_requested and not close_received
        return _Response(self, connection, response, reusable)

    def close(self):
        with self._condition:
            self._closed = True
            connections = list(self._connections)
            self._connections.clear()
            self._idle.clear()
            self._condition.notify_all()
        for connection in connections:
            connection.close()

    def __del__(self):
        self.close()
