"""Compile packages served as ordinary files, without a publishing service."""

import functools
import http.server
import os
import shutil
import subprocess
import sys
import threading
import tomllib
from pathlib import Path


def run(arguments):
    environment = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}
    result = subprocess.run(arguments, capture_output=True, text=True, env=environment)
    assert result.returncode == 0, (arguments, result.stdout, result.stderr)
    return result


def manifest(name, version, kind="library", dependencies=""):
    return (
        f'schema = 1\n[cone]\ngroup = "test"\nname = "{name}"\n'
        f'version = "{version}"\nkind = "{kind}"\n[dependencies]\n{dependencies}'
    )


def main():
    scoop, scoopc, pm, directory, sysroot, cone_cache, target, *compile_args = sys.argv[1:]
    work = Path(directory)
    site = work / "static"
    base = site / "repo"
    run([pm, "registry", "init", "--root", base])
    requests = []

    class Handler(http.server.SimpleHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            super().do_GET()

        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(
        ("127.0.0.1", 0), functools.partial(Handler, directory=site)
    )
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    url = f"http://127.0.0.1:{server.server_port}/repo/"

    def package(name, version, source, dependency=False, native=False):
        author = work / "author" / name / version
        (author / "src").mkdir(parents=True)
        declaration = (
            f'"test:leaf" = {{version = "1.0.0", registry = "{url}"}}' if dependency else ""
        )
        config = manifest(name, version, dependencies=declaration)
        if native:
            config = config.replace(
                "[dependencies]", f'supported-targets = ["{target}"]\n[dependencies]'
            )
            config += f'\n[[native.libraries]]\nname="fixture"\nkind="static"\nfiles={{"{target}"="native/supplied.a"}}\n'
            (author / "native").mkdir()
            shutil.copyfile(work / "supplied.a", author / "native/supplied.a")
        (author / "Cone.toml").write_text(config)
        (author / "src/value.scoop").write_text(source)
        output = work / "distribution"
        arguments = [
            pm,
            "package",
            author,
            "--target-dir",
            output,
            "--package-cache-dir",
            work / "author-cache",
        ]
        if native and version == "1.2.0":
            arguments.extend(
                ["--check", "--target", target, "--sysroot", sysroot, "--scoopc", scoopc]
            )
        run(arguments)
        run(
            [
                pm,
                "registry",
                "add",
                "--root",
                base,
                output / "package" / "test" / name / f"{version}.tar.zst",
            ]
        )

    def leaf(version, value):
        native = version != "1.0.0"
        implementation = (
            f'@Extern(lib = "fixture", name = "registry_answer")\nprivate fun nativeAnswer(): Int\n'
            f"public fun value(): Int {{ @Unsafe {{ return nativeAnswer() - {42 - value} }} }}"
        )
        package(
            "leaf",
            version,
            "package test.leaf\n"
            + (implementation if native else f"public fun value(): Int = {value}"),
            native=native,
        )

    def source(project, expected):
        (project / "src/main.scoop").write_text(
            "package test\nimport test.top.selected\n"
            f"fun main() {{ if (selected() != {expected}) throw IllegalStateException() }}\n"
        )

    def invoke(project, *options):
        return run(
            [
                scoop,
                "--package-manager",
                pm,
                "run",
                str(project),
                "--release",
                *compile_args,
                "--sysroot",
                sysroot,
                "--scoopc",
                scoopc,
                "--cache-dir",
                cone_cache,
                "--package-cache",
                str(work / "packages"),
                "--message-format",
                "json",
                *options,
            ]
        )

    def selected(project):
        lock = tomllib.loads((project / "Cone.lock").read_text())
        return next(
            p["coordinate"].split(":")[2]
            for p in lock["resolutions"][0]["nodes"]
            if p["coordinate"].startswith("test:leaf:")
        )

    try:
        leaf("1.0.0", 1)
        leaf("1.2.0", 2)
        package(
            "top",
            "1.0.0",
            "package test.top\nimport test.leaf.value\npublic fun selected(): Int = value()\n",
            True,
        )
        projects = [work / name for name in ("one", "two")]
        for project in projects:
            (project / "src").mkdir(parents=True)
            (project / "Cone.toml").write_text(
                manifest(
                    project.name,
                    "1.0.0",
                    "executable",
                    f'"test:top" = {{version = "1.0.0", registry = "{url}"}}\n',
                )
            )
            source(project, 2)
            assert not (project / "Cone.lock").exists()
            invoke(project)
            assert selected(project) == "1.2.0"
        assert requests.count("/repo/archives/test/top/1.0.0.tar.zst") == 1, requests
        assert requests.count("/repo/archives/test/leaf/1.2.0.tar.zst") == 1, requests
        assert "/repo/archives/test/leaf/1.0.0.tar.zst" not in requests, requests
        assert requests.count(f"/repo/archives/test/leaf/1.2.0/{target}.tar.zst") == 1, requests
        count = len(requests)
        leaf("1.3.0", 3)
        invoke(projects[0])
        assert selected(projects[0]) == "1.2.0"
        assert len(requests) == count, requests[count:]
        run(
            [
                pm,
                "update",
                str(projects[0]),
                "--target",
                target,
                "--package",
                "test:leaf",
                "--sysroot",
                sysroot,
                "--package-cache-dir",
                str(work / "packages"),
            ]
        )
        assert selected(projects[0]) == "1.3.0"
        native_url = f"/repo/archives/test/leaf/1.3.0/{target}.tar.zst"
        assert native_url not in requests, requests
        run(
            [
                pm,
                "fetch",
                projects[0],
                "--target",
                target,
                "--sysroot",
                sysroot,
                "--package-cache-dir",
                work / "packages",
            ]
        )
        assert requests.count(native_url) == 1, requests
        source(projects[0], 3)
        count = len(requests)
        for project in projects:
            result = invoke(project, "--frozen")
            assert not result.stdout, result.stdout
        assert len(requests) == count, requests[count:]
    finally:
        server.shutdown()
        server.server_close()
        thread.join()
    sys.stdout.buffer.write(b"static registry consumption passed\n")


if __name__ == "__main__":
    main()
