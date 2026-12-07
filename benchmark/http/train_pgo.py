"""Train the Scoop HTTP server with a fixed number of verified keep-alive requests."""

import argparse
import http.client
import json
import socket
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path

import psutil
from common import environment, save, stop, verify_response
from compare_nursery import response


def train_connection(port, cycles):
    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=30)) as connection:
        connection.connect()
        initial = connection.sock
        for _ in range(cycles):
            for route in ("small", "small", "small", "small", "json"):
                verify_response(connection, route)
                if connection.sock is not initial:
                    raise RuntimeError("training connection was replaced")
    return cycles


def train(binary, cycles, connections, port, perf_data=None):
    if port == 0:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
    binary = binary.resolve()
    command = [str(binary), "4", str(port), "nursery"]
    if perf_data is not None:
        command = [
            "perf",
            "record",
            "-e",
            "cycles:u",
            "-j",
            "any,u",
            "--buildid-all",
            "-o",
            str(perf_data),
            "--",
            *command,
        ]
    server = subprocess.Popen(
        command,
        env=environment(),
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        if response(server) != "READY":
            raise RuntimeError("HTTP server did not become ready")
        process = psutil.Process(server.pid)
        if perf_data is not None:
            # perf owns the recording; only the HTTP server's CPU belongs in this metric.
            children = [p for p in process.children() if Path(p.exe()) == binary]
            if len(children) != 1:
                raise RuntimeError("cannot identify the HTTP server started by perf")
            process = children[0]
        with ThreadPoolExecutor(max_workers=connections) as clients:
            start = process.cpu_times()
            before = time.monotonic()
            per_connection, extra = divmod(cycles, connections)
            requests = [
                clients.submit(train_connection, port, per_connection + (index < extra))
                for index in range(connections)
            ]
            completed = sum(request.result() for request in requests)
            elapsed = time.monotonic() - before
            end = process.cpu_times()
        server.stdin.close()
        if server.wait(timeout=60) != 0:
            raise RuntimeError(f"HTTP server exited with status {server.returncode}")
        return {
            "workers": 4,
            "connections": connections,
            "completed": {"small": 4 * completed, "json": completed},
            "server_cpu_seconds": end.user - start.user + end.system - start.system,
            "elapsed_seconds": elapsed,
        }
    finally:
        server.stdin.close()
        stop(server)
        server.stdout.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--cycles", type=int, default=400, help="four small requests and one JSON")
    parser.add_argument("--connections", type=int, default=8)
    parser.add_argument(
        "--port",
        type=int,
        default=0,
        help="port recorded with instrument --no-run (0 selects a free port)",
    )
    parser.add_argument("--output", type=Path)
    parser.add_argument("--perf-data", type=Path, help="record the Release server with Linux perf")
    args = parser.parse_args()
    if not 1 <= args.connections <= args.cycles:
        parser.error("cycles must be at least the positive connection count")
    if not 0 <= args.port <= 65535:
        parser.error("port must be between 0 and 65535")
    result = train(args.binary, args.cycles, args.connections, args.port, args.perf_data)
    if args.output:
        save(args.output, result)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
