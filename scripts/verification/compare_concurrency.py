"""Short, isolated old/new concurrency measurements against identical servers."""

from __future__ import annotations

import argparse
import contextlib
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import socket
import socketserver
import statistics
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


LIVE_CODES = [
    "sh600000", "sh600004", "sh600009", "sh600010",
    "sh600011", "sh600015", "sh600016", "sh600018",
    "sz000001", "sz000002", "sz000063", "sz000100",
    "sz000333", "sz000338", "sz000651", "sz000858",
]


def python_worker(arguments):
    sys.path.insert(0, arguments.package)
    from eltdx import F10Client, TdxClient
    from eltdx.transport import PooledSocketTransport

    startup = time.perf_counter()
    data_rows = None
    if arguments.mode in ("http", "http-live"):
        client = F10Client(base_url=arguments.host, timeout=2)
        entry, params = (
            ("CWServ.tdxf10_gg_comreq", ("gpquery", "600000"))
            if arguments.mode == "http-live" else ("CWServ.benchmark", ("value",))
        )
        try:
            assert client.params(entry, *params).ok
            startup_s = time.perf_counter() - startup
            measured = time.perf_counter()
            data_rows = 0
            for _request in range(arguments.size):
                response = client.params(entry, *params)
                assert response.ok
                current_rows = sum(len(table.rows) for table in response.result_sets)
                if arguments.mode == "http-live":
                    assert current_rows > 0
                data_rows += current_rows
            elapsed_s = time.perf_counter() - measured
            rows = arguments.size
        finally:
            getattr(client, "close", lambda: None)()
    else:
        codes = LIVE_CODES[:arguments.size] if arguments.mode == "live" else [
            f"sh{600001 + index}" for index in range(arguments.size)
        ]
        transport = PooledSocketTransport(
            [arguments.host], pool_size=arguments.pool, timeout=2,
            heartbeat_interval=None, probe_hosts=False,
        )
        client = TdxClient(transport=transport, probe_hosts=False)
        try:
            client.connect()
            client.trades.today(codes, count=arguments.count, batch_size=arguments.pool)
            startup_s = time.perf_counter() - startup
            measured = time.perf_counter()
            result = client.trades.today(codes, count=arguments.count, batch_size=arguments.pool)
            elapsed_s = time.perf_counter() - measured
            assert list(result) == codes
            lengths = [page.count for page in result.values()]
            assert all(0 < length <= arguments.count for length in lengths)
            if arguments.mode != "live":
                assert lengths == [arguments.count] * len(codes)
            rows = sum(lengths)
        finally:
            client.close()
    print(json.dumps(dict(startup_s=startup_s, elapsed_s=elapsed_s, rows=rows, data_rows=data_rows)))


class Metrics:
    def __init__(self):
        self.lock = threading.Lock()
        self.accepted = 0
        self.requests = 0
        self.active = 0
        self.peak = 0
        self.errors = []

    def accept(self):
        with self.lock:
            self.accepted += 1

    def begin(self):
        with self.lock:
            self.requests += 1
            self.active += 1
            self.peak = max(self.peak, self.active)

    def end(self):
        with self.lock:
            self.active -= 1

    def snapshot(self):
        with self.lock:
            return dict(
                accepted=self.accepted, requests=self.requests,
                peak_inflight=self.peak, errors=list(self.errors),
            )


def read_exact(connection, size):
    result = bytearray()
    while len(result) < size:
        data = connection.recv(size - len(result))
        if not data:
            raise EOFError
        result.extend(data)
    return result


def response_frame(message_id, command, payload):
    size = len(payload).to_bytes(2, "little")
    return (
        b"\xb1\xcb\x74\x00\x00" + message_id + b"\x00"
        + command.to_bytes(2, "little") + size + size + payload
    )


def handshake_payload():
    payload = bytearray(189)
    payload[1:3] = (2026).to_bytes(2, "little")
    payload[3:9] = bytes((15, 8, 30, 10, 0, 0))
    payload[42:46] = (20260815).to_bytes(4, "little")
    payload[50:54] = (20260815).to_bytes(4, "little")
    payload[68:152] = b"native-loopback".ljust(84, b"\x00")
    payload[160:189] = b"eltdx-3-runtime".ljust(29, b"\x00")
    return payload


class QuoteHandler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.request.settimeout(5)
        self.server.metrics.accept()
        try:
            while True:
                header = read_exact(self.request, 12)
                length = int.from_bytes(header[6:8], "little")
                body = read_exact(self.request, length - 2)
                command = int.from_bytes(header[10:12], "little")
                if command == 0x000D:
                    payload = handshake_payload()
                elif command == 0x0004:
                    payload = bytes(6) + (20260815).to_bytes(4, "little")
                elif command == 0x0FC5:
                    self.server.metrics.begin()
                    try:
                        index = int(body[2:8]) - 600001
                        delay = self.server.delay
                        if self.server.skew:
                            delay = 0.080 if index % 8 == 0 else 0.005
                        time.sleep(delay)
                        payload = b"\x01\x00\x35\x02\xa8\x0f\x01\x01\x02\x00"
                        self.request.sendall(response_frame(header[1:5], command, payload))
                    finally:
                        self.server.metrics.end()
                    continue
                else:
                    raise ValueError(f"unexpected command {command:#x}")
                self.request.sendall(response_frame(header[1:5], command, payload))
        except EOFError:
            pass
        except Exception as error:
            self.server.metrics.errors.append(repr(error))


class QuoteServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True
    request_queue_size = 64


class HttpHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def setup(self):
        super().setup()
        self.connection.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.server.metrics.accept()
        time.sleep(0.015)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.server.metrics.begin()
        try:
            time.sleep(0.002)
            payload = b'{"ErrorCode":0,"ResultSets":[],"Extra":{"value":1}}'
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
            self.wfile.flush()
        finally:
            self.server.metrics.end()

    def log_message(self, format, *arguments):
        pass


@contextlib.contextmanager
def local_server(mode):
    if mode == "http":
        server = ThreadingHTTPServer(("127.0.0.1", 0), HttpHandler)
        host = f"http://127.0.0.1:{server.server_port}/TQLEX"
    else:
        server = QuoteServer(("127.0.0.1", 0), QuoteHandler)
        server.delay = 0.010 if mode == "uniform" else 0
        server.skew = mode == "skew"
        host = f"127.0.0.1:{server.server_address[1]}"
    server.metrics = Metrics()
    thread = threading.Thread(target=server.serve_forever, kwargs=dict(poll_interval=0.02), daemon=True)
    thread.start()
    try:
        yield host, server.metrics
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2)


def run_worker(command):
    import psutil

    environment = dict(os.environ)
    for name in list(environment):
        if name.lower() in ("http_proxy", "https_proxy", "all_proxy", "pythonpath"):
            del environment[name]
    environment["NO_PROXY"] = "*"
    environment["no_proxy"] = "*"
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=environment)
    observed = psutil.Process(process.pid)
    stop = threading.Event()
    peak_threads = 0

    def sample():
        nonlocal peak_threads
        while not stop.is_set():
            try:
                peak_threads = max(peak_threads, observed.num_threads())
            except psutil.Error:
                break
            stop.wait(0.005)

    sampler = threading.Thread(target=sample, daemon=True)
    sampler.start()
    try:
        stdout, stderr = process.communicate(timeout=25)
    except subprocess.TimeoutExpired:
        process.kill()
        stdout, stderr = process.communicate()
        return dict(error="worker exceeded 25 seconds", stdout=stdout, stderr=stderr)
    finally:
        stop.set()
        sampler.join(timeout=1)
    if process.returncode:
        return dict(error=f"worker exit {process.returncode}", stdout=stdout, stderr=stderr, peak_threads=peak_threads)
    try:
        result = json.loads(stdout.strip())
    except ValueError:
        return dict(error="invalid worker output", stdout=stdout, stderr=stderr)
    result["peak_threads"] = peak_threads
    return result


def run_comparison(arguments):
    packages = dict(baseline=arguments.baseline_package, candidate=arguments.candidate_package)
    binaries = dict(baseline=arguments.baseline_rust, candidate=arguments.candidate_rust)
    report = dict(
        platform=platform.platform(), python=sys.version, logical_cpus=os.cpu_count(),
        profile="dev, unoptimized + debuginfo", trials=arguments.trials,
        measured_at_utc=datetime.now(timezone.utc).isoformat(),
        baseline_revision=arguments.baseline_revision, packages={}, samples=[], summary=[],
    )
    for version, package in packages.items():
        native = next(Path(package).glob("eltdx/_native*.so"))
        report["packages"][version] = dict(path=package, native_sha256=hashlib.sha256(native.read_bytes()).hexdigest())
    if report["packages"]["baseline"]["native_sha256"] == report["packages"]["candidate"]["native_sha256"]:
        raise ValueError("baseline and candidate unexpectedly contain the same native extension")
    scenarios = [("uniform", 1, 64, 1), ("uniform", 8, 64, 1), ("skew", 8, 64, 1), ("http", 4, 16, 1)]
    if arguments.modes and "zero" in arguments.modes:
        scenarios.append(("zero", 8, 64, 1))
    if arguments.live_host:
        scenarios.extend([("live", 1, 16, 10), ("live", 8, 16, 10)])
    if arguments.f10_url:
        scenarios.append(("http-live", 4, 8, 1))
    for mode, pool, size, count in scenarios:
        if arguments.modes and mode not in arguments.modes:
            continue
        if arguments.pools and pool not in arguments.pools:
            continue
        for language in arguments.languages:
            for trial in range(arguments.trials):
                versions = ("baseline", "candidate") if trial % 2 == 0 else ("candidate", "baseline")
                for version in versions:
                    if mode == "live":
                        server_context = contextlib.nullcontext((arguments.live_host, None))
                    elif mode == "http-live":
                        server_context = contextlib.nullcontext((arguments.f10_url, None))
                    else:
                        server_context = local_server(mode)
                    with server_context as (host, metrics):
                        if language == "python":
                            command = [sys.executable, "-S", str(Path(__file__).resolve()), "--worker",
                                       "--package", packages[version], "--mode", mode, "--host", host,
                                       "--pool", str(pool), "--size", str(size), "--count", str(count)]
                        else:
                            command = [binaries[version], mode, host, str(pool), str(size), str(count)]
                        sample = dict(mode=mode, pool=pool, size=size, count=count, language=language, version=version, trial=trial + 1)
                        sample.update(run_worker(command))
                        if metrics is not None:
                            sample["server"] = metrics.snapshot()
                            expected_requests = size + 1 if mode == "http" else size * 2
                            if sample["server"]["requests"] != expected_requests or sample["server"]["errors"]:
                                sample["error"] = "server correctness check failed"
                        report["samples"].append(sample)
                        print(json.dumps(sample), flush=True)
                        Path(arguments.output).write_text(json.dumps(report, indent=2) + "\n")
                        if mode == "live":
                            time.sleep(0.1)
            summary = dict(mode=mode, pool=pool, language=language)
            for version in ("baseline", "candidate"):
                samples = [sample for sample in report["samples"] if sample["mode"] == mode and sample["pool"] == pool and sample["language"] == language and sample["version"] == version]
                valid = [sample for sample in samples if "error" not in sample]
                summary[version] = dict(passed=len(valid), total=len(samples))
                if valid:
                    summary[version].update(
                        median_s=statistics.median(sample["elapsed_s"] for sample in valid),
                        min_s=min(sample["elapsed_s"] for sample in valid),
                        max_s=max(sample["elapsed_s"] for sample in valid),
                        median_startup_s=statistics.median(sample["startup_s"] for sample in valid),
                        peak_threads=max(sample["peak_threads"] for sample in valid),
                    )
            if all("median_s" in summary[version] for version in ("baseline", "candidate")):
                summary["speedup"] = summary["baseline"]["median_s"] / summary["candidate"]["median_s"]
            report["summary"].append(summary)
    Path(arguments.output).write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report["summary"], indent=2))
    if any("error" in sample for sample in report["samples"]):
        raise SystemExit("one or more benchmark samples failed, see the JSON report")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", action="store_true")
    parser.add_argument("--package")
    parser.add_argument("--mode")
    parser.add_argument("--host")
    parser.add_argument("--pool", type=int, default=8)
    parser.add_argument("--size", type=int, default=64)
    parser.add_argument("--count", type=int, default=1)
    parser.add_argument("--baseline-package")
    parser.add_argument("--candidate-package")
    parser.add_argument("--baseline-rust")
    parser.add_argument("--candidate-rust")
    parser.add_argument("--baseline-revision")
    parser.add_argument("--output")
    parser.add_argument("--live-host")
    parser.add_argument("--f10-url")
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--modes", nargs="+", choices=("uniform", "skew", "http", "live", "zero", "http-live"))
    parser.add_argument("--pools", nargs="+", type=int)
    parser.add_argument("--languages", nargs="+", choices=("python", "rust"), default=("python", "rust"))
    arguments = parser.parse_args()
    if arguments.worker:
        python_worker(arguments)
    else:
        run_comparison(arguments)


if __name__ == "__main__":
    main()
