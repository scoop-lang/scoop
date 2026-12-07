"""Shared inputs and process handling for the local HTTP comparison."""

import http.client
import json
import os
import subprocess
import time
from contextlib import closing
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parent
REPO = ROOT.parents[1]
VARIANTS = ("scoop", "nethttp", "gin", "axum")
CASES = ("plaintext", "small", "large", "json", "echo")
DATE = "Thu, 01 Jan 2026 00:00:00 GMT"
JSON_VALUE = {"message": "Hello, World!", "id": 42, "ok": True}
JSON_BYTES = json.dumps(JSON_VALUE, separators=(",", ":")).encode()


def integers(value):
    return [int(part) for part in value.split(",")]


def environment():
    excluded = {
        "GOGC",
        "GOMEMLIMIT",
        "GODEBUG",
        "GOMAXPROCS",
        "GOFLAGS",
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "SCOOP_SYSROOT",
        "SCOOP_RECEIVER_PROFILE",
        "DYLD_INSERT_LIBRARIES",
        "LD_PRELOAD",
    }
    return {
        key: value
        for key, value in os.environ.items()
        if key not in excluded and not key.startswith(("SCOOP_GC_", "CARGO_PROFILE_RELEASE_"))
    }


def save(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n")


def snapshot(pid):
    process = psutil.Process(pid)
    with process.oneshot():
        cpu = process.cpu_times()
        return {
            "user_s": cpu.user,
            "system_s": cpu.system,
            "rss_bytes": process.memory_info().rss,
            "threads": process.num_threads(),
        }


def stop(child):
    if child is not None and child.poll() is None:
        child.terminate()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def start(work, directory, variant, workers, port):
    manifest = json.loads((work / "build.json").read_text())
    command = [
        manifest["binaries"][variant],
        str(workers),
        str(port),
        *manifest.get("server_arguments", []),
    ]
    output = (directory / "server.stdout").open("w")
    errors = (directory / "server.stderr").open("w")
    try:
        child = subprocess.Popen(command, env=environment(), stdout=output, stderr=errors)
    finally:
        output.close()
        errors.close()
    deadline = time.monotonic() + 30
    try:
        while "READY" not in (directory / "server.stdout").read_text():
            if child.poll() is not None:
                raise RuntimeError((directory / "server.stderr").read_text())
            if time.monotonic() >= deadline:
                raise TimeoutError("server readiness timeout")
            time.sleep(0.02)
    except BaseException:
        stop(child)
        raise
    return child, command


def verify_response(connection, case, *, method=None, payload=None):
    method = method or ("POST" if case == "echo" else "GET")
    content_type = (
        "text/plain; charset=utf-8" if case == "plaintext" else "application/octet-stream"
    )
    if case == "json":
        content_type = "application/json"
    expected = {
        "plaintext": b"Hello, World!",
        "small": b"x" * 1024,
        "large": b"x" * 65536,
        "json": JSON_BYTES,
        "echo": b"x" * 1024 if payload is None else payload,
    }[case]
    headers = {"Content-Type": "application/octet-stream"} if method == "POST" else {}
    connection.request(
        method, "/" + case, body=expected if method == "POST" else None, headers=headers
    )
    response = connection.getresponse()
    body = response.read()
    assert response.status == 200, (case, response.status, body[:200])
    assert response.version == 11 and not response.will_close, (case, response.getheaders())
    assert response.getheader("Content-Type") == content_type, (case, response.getheaders())
    assert response.getheader("Date") == DATE, (case, response.getheaders())
    assert int(response.getheader("Content-Length")) == len(expected), (case, response.getheaders())
    assert response.getheader("Transfer-Encoding") is None, (case, response.getheaders())
    if method == "HEAD":
        assert body == b"", (case, body[:200])
    elif case == "json":
        assert json.loads(body) == JSON_VALUE and len(body) == len(JSON_BYTES), body
    else:
        assert body == expected, (case, len(body), len(expected))
    return {
        "case": case,
        "method": method,
        "body_bytes": len(body),
        "headers": response.getheaders(),
    }


def preflight(port):
    results = []
    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=5)) as connection:
        for repeat in range(2):
            for case in CASES:
                payload = bytes((index * 17 + repeat) % 256 for index in range(1024))
                results.append(verify_response(connection, case, payload=payload))
        for case in ("plaintext", "small", "large"):
            results.append(verify_response(connection, case, method="HEAD"))
        results.append(verify_response(connection, "echo", payload=b""))
    return results
