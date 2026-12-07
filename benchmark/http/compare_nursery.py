"""Compare default and raised nursery floors after identical HTTP warmup."""

import argparse
import http.client
import select
import socket
import subprocess
import time
from contextlib import closing
from pathlib import Path

import psutil
from common import environment, save, stop, verify_response
from measure import load_command, load_result


def response(server):
    if not select.select([server.stdout], [], [], 15)[0]:
        raise TimeoutError("server did not report its state")
    return server.stdout.readline().strip()


def state(server, command):
    server.stdin.write(command + "\n")
    server.stdin.flush()
    keys = ("min_mib", "max_mib", "target", "floor", "allocated", "minor", "pause_ns")
    return dict(zip(keys, map(int, response(server).split()), strict=True))


def load(args, case, seconds, server):
    command = load_command(args, case, seconds)
    if args.client_cpus:
        command = ["taskset", "-c", args.client_cpus, *command]
    peak_rss = 0
    with subprocess.Popen(
        command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    ) as child:
        while True:
            peak_rss = max(peak_rss, server.memory_info().rss)
            try:
                output, errors = child.communicate(timeout=0.1)
                break
            except subprocess.TimeoutExpired:
                continue
        if child.returncode:
            raise RuntimeError(errors)
    result = load_result(output)
    return result, peak_rss


def sample(args, case, mode, directory):
    directory.mkdir(parents=True)
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        args.port = sock.getsockname()[1]
    command = [str(args.binary), "4", str(args.port), "nursery"]
    if args.server_cpus:
        command = ["taskset", "-c", args.server_cpus, *command]
    with (directory / "server.stderr").open("w") as err:
        server = subprocess.Popen(
            command,
            env=environment(),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=err,
            text=True,
        )
        try:
            assert response(server) == "READY"
            process = psutil.Process(server.pid)
            with closing(
                http.client.HTTPConnection("127.0.0.1", args.port, timeout=5)
            ) as connection:
                verify_response(connection, case)
            warmup, _ = load(args, case, 2, process)
            before = state(server, "4 32" if mode == "floor4" else "state")
            assert (before["min_mib"], before["max_mib"]) == (4 if mode == "floor4" else 1, 32)
            start_cpu = process.cpu_times()
            started = time.monotonic()
            measured, rss = load(args, case, 8, process)
            elapsed = time.monotonic() - started
            end_cpu = process.cpu_times()
            after = state(server, "state")
            assert after["minor"] > before["minor"] and after["allocated"] > before["allocated"]
            # Exercise a lower cap in the same live server after the timed window.
            lower = state(server, "1 1")
            assert (lower["min_mib"], lower["max_mib"]) == (1, 1)
            with closing(
                http.client.HTTPConnection("127.0.0.1", args.port, timeout=5)
            ) as connection:
                verify_response(connection, case)
            server.stdin.close()
            assert server.wait(timeout=15) == 0
            cpu = end_cpu.user + end_cpu.system - start_cpu.user - start_cpu.system
            record = {
                "case": case,
                "mode": mode,
                "warmup": warmup,
                "measured": measured,
                "before": before,
                "after": after,
                "lower": lower,
                "rss": rss,
                "cpu_seconds": cpu,
                "elapsed_seconds": elapsed,
            }
            save(directory / "result.json", record)
            print(directory.name, measured["requests"], measured["errors"], flush=True)
            assert not any(warmup["errors"].values()) and not any(measured["errors"].values())
        finally:
            stop(server)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--server-cpus")
    parser.add_argument("--client-cpus")
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    args.binary = args.binary.resolve()
    args.connections, args.client_threads, args.rate = 64, 8, None
    for repeat in range(args.repeats):
        for offset, case in enumerate(("small", "json")):
            modes = ("default", "floor4") if (repeat + offset) % 2 == 0 else ("floor4", "default")
            for mode in modes:
                sample(args, case, mode, args.output / f"{case}-{mode}-{repeat + 1}")


if __name__ == "__main__":
    main()
