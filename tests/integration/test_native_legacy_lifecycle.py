from __future__ import annotations

import json
import os
import subprocess
import sys
import time
from threading import Event, Thread

import pytest

from eltdx.exceptions import ConnectionClosedError
from eltdx.protocol.constants import TYPE_REFRESH_STREAM
from eltdx.transport import PooledSocketTransport, SocketTransport

from loopback_support import (
    ScriptedServer,
    answer_handshake,
    read_request,
    response_bytes,
    wait_for_peer_close,
)


COMMAND = 0x0FC5
PAYLOAD = dict(code="sh600001", start=0, count=1)


def _transport(transport_type, host):
    options = dict(timeout=1, heartbeat_interval=None)
    if transport_type is PooledSocketTransport:
        options["pool_size"] = 1
    return transport_type([host], **options)


def _query(transport, mode):
    if mode == "raw":
        return transport.execute(COMMAND, PAYLOAD)
    if mode == "single":
        return transport.sdk_trades(COMMAND, PAYLOAD)
    return transport._sdk_batch(
        "trades", COMMAND,
        [dict(PAYLOAD, code=f"sh{600001 + index}") for index in range(3)],
        workers=3,
    )


def _answer_trades(connection):
    answer_handshake(connection)
    while True:
        try:
            message, command, _ = read_request(connection)
        except EOFError:
            return
        assert command == COMMAND
        connection.sendall(response_bytes(message, command, b"\x00\x00"))


def _thread_reuse(transport_name):
    def thread_count():
        output = subprocess.check_output(
            ["ps", "-M", "-p", str(os.getpid())], text=True,
        )
        return len(output.strip().splitlines()) - 1

    def handler(connection):
        answer_handshake(connection)
        message, command, _ = read_request(connection)
        assert command == COMMAND
        connection.sendall(response_bytes(0x290001, TYPE_REFRESH_STREAM, b"\x93\x93"))
        connection.sendall(response_bytes(message, command, b"\x00\x00"))
        wait_for_peer_close(connection)

    transport_type = globals()[transport_name]
    baseline = thread_count()
    counts = []
    with ScriptedServer([handler, handler]) as server:
        transport = _transport(transport_type, server.host)
        try:
            for generation in range(2):
                transport.connect()
                assert len(transport._sdk_batch(
                    "trades", COMMAND, [PAYLOAD], workers=1,
                )) == 1
                push = transport.poll_push(timeout=0.5, parse=False)
                assert push is not None and push.msg_type == TYPE_REFRESH_STREAM
                assert transport.drain_pushes() == []
                transport.close()
                transport.close()
                assert server.wait_for_handlers(generation + 1)
                expected = baseline + (1 if generation == 0 else 0)
                deadline = time.monotonic() + 0.5
                count = thread_count()
                while count != expected and time.monotonic() < deadline:
                    time.sleep(0.005)
                    count = thread_count()
                counts.append(count)
                assert count == expected, (baseline, generation, counts)
        finally:
            transport.close()
    print(json.dumps(dict(baseline=baseline, after_close=counts)))


@pytest.mark.skipif(sys.platform != "darwin", reason="uses macOS native thread enumeration")
@pytest.mark.parametrize("transport_type", [SocketTransport, PooledSocketTransport])
def test_explicit_close_reclaims_native_threads_and_preserves_reuse_and_pushes(transport_type):
    environment = dict(os.environ, PYTHONPATH=os.pathsep.join(sys.path))
    completed = subprocess.run(
        [sys.executable, "-c",
         "from test_native_legacy_lifecycle import _thread_reuse; "
         f"_thread_reuse({transport_type.__name__!r})"],
        capture_output=True, text=True, env=environment, timeout=10,
    )
    assert completed.returncode == 0, completed.stdout + completed.stderr
    counts = json.loads(completed.stdout)
    assert counts["after_close"][-1] == counts["baseline"]


@pytest.mark.parametrize("transport_type", [SocketTransport, PooledSocketTransport])
@pytest.mark.parametrize("mode", ["raw", "single", "batch"])
def test_close_cancels_inflight_work_and_allows_same_object_queries(transport_type, mode):
    requested = Event()
    retired = Event()
    failures = []

    def blocked(connection):
        answer_handshake(connection)
        _, command, _ = read_request(connection)
        assert command == COMMAND
        requested.set()
        wait_for_peer_close(connection)
        retired.set()

    with ScriptedServer([blocked, _answer_trades]) as server:
        transport = _transport(transport_type, server.host)

        def query():
            try:
                _query(transport, mode)
            except BaseException as error:
                failures.append(error)

        worker = Thread(target=query, daemon=True)
        worker.start()
        try:
            assert requested.wait(1)
            transport.close()
            worker.join(timeout=1)
            assert not worker.is_alive()
            assert retired.wait(1)
            assert len(failures) == 1
            assert isinstance(failures[0], ConnectionClosedError)
            result = _query(transport, mode)
            assert len(result) == 3 if mode == "batch" else result.count == 0
        finally:
            transport.close()
            worker.join(timeout=1)
        assert server.wait_for_handlers(2)
