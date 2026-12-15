"""Prepare two ordinary registry versions for per-root workspace resolution."""

import functools
import http.server
import os
import subprocess
import sys
import threading
from pathlib import Path

pm, directory, sysroot, target = sys.argv[1:]
work = Path(directory)
site = work / "registry"
project = work / "project"
os.environ.update(NO_PROXY="127.0.0.1", no_proxy="127.0.0.1")


def run(*args):
    result = subprocess.run([pm, *args], capture_output=True, text=True)
    assert result.returncode == 0, (args, result.stderr)


class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


run("registry", "init", "--root", site)
for number in (1, 2):
    run("package", work / f"value{number}", "--offline", "--target-dir", work)
    archive = work / "package/scoop/scoop.platform" / f"{number}.0.0.tar.zst"
    run("registry", "add", "--root", site, archive)

with http.server.ThreadingHTTPServer(
    ("127.0.0.1", 0), functools.partial(Handler, directory=site)
) as server:
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        for root in (project, work / "shared"):
            with (root / "Cone.toml").open("a") as handle:
                handle.write(f'\n[registry]\ndefault = "http://127.0.0.1:{server.server_port}/"\n')
        run(
            "resolve",
            project,
            "--workspace",
            "--target",
            target,
            "--sysroot",
            sysroot,
            "--package-cache-dir",
            work / "packages",
        )
    finally:
        server.shutdown()
        thread.join()
