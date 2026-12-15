"""Compile packages served as ordinary files, without a publishing service."""

import functools
import http.server
import json
import os
import shutil
import subprocess
import sys
import threading
import tomllib
from pathlib import Path

ENVIRONMENT = {**os.environ, "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1"}


def run(arguments, expected=0):
    result = subprocess.run(arguments, capture_output=True, text=True, env=ENVIRONMENT)
    assert result.returncode == expected, (arguments, result.stdout, result.stderr)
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
    native_path = f"/repo/archives/test/leaf/1.2.0/{target}.tar.zst"
    announced = threading.Event()

    class Handler(http.server.SimpleHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            # The driver must relay the announcement while prepare is still running.
            if self.path == native_path and not announced.wait(10):
                self.send_error(504, "no live archive progress")
                return
            super().do_GET()

        def send_header(self, keyword, value):
            if self.path == native_path and keyword.lower() == "content-length":
                return
            super().send_header(keyword, value)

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

    def invoke(project, *options, live=False, cache="packages", expected=0):
        arguments = [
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
            str(work / cache),
            *options,
        ]
        if not live:
            result = run([*arguments, "--message-format", "json"], expected)
            for line in result.stderr.splitlines():
                json.loads(line)
            return result
        with subprocess.Popen(
            arguments, stderr=subprocess.PIPE, text=True, env=ENVIRONMENT
        ) as process:
            log = []
            for line in process.stderr:
                log.append(line)
                if f"Downloading test:leaf:1.2.0 ({target})" in line:
                    announced.set()
                    native_status = len(log)
            assert process.wait() == 0, log
        assert announced.is_set(), log
        assert "/s" in log[native_status] and " / " not in log[native_status], log
        assert sum("Updating" in line for line in log) == 1, log
        assert any("Downloaded 2 packages (3 archives," in line for line in log), log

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
            invoke(project, live=project == projects[0])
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
        update = run(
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
        assert "Updating" in update.stderr and "Downloading test:leaf:1.3.0" in update.stderr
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
        # A script has no workspace. Only the user registry supplies its direct
        # dependency, even beside a broken manifest and an unrelated lock.
        home = work / "home"
        ENVIRONMENT.update(HOME=str(home), XDG_CONFIG_HOME=str(home), APPDATA=str(home))
        config_root = home / "Library/Application Support" if sys.platform == "darwin" else home
        config = config_root / "scoop/config.toml"
        config.parent.mkdir(parents=True)
        config.write_text(f'[registry]\ndefault = "{url}"\n')
        script = home / "project.scoop"
        (home / "Cone.toml").write_text("[invalid")
        lock = home / "Cone.lock"
        lock.write_text("keep this lock")
        script.write_text(
            "//! dep: test:top:1.0.0\nimport test.top.selected\n"
            "fun main() { println(selected()) }\n"
        )
        cache = "script-packages"
        offline = invoke(script, "--offline", cache=cache, expected=1)
        diagnostic = json.loads(offline.stderr)
        assert diagnostic["code"] == "E2112", diagnostic
        assert diagnostic["origin"]["start"] == 0 and "test:top" in diagnostic["message"]
        assert len(requests) == count, requests[count:]
        result = invoke(script, cache=cache)
        assert result.stdout == "3\n", result.stdout
        assert "/repo/archives/test/top/1.0.0.tar.zst" in requests[count:]
        assert native_url in requests[count:]
        count = len(requests)
        assert invoke(script, "--frozen", cache=cache).stdout == "3\n"
        # Pin the older exact release even though newer compatible versions exist.
        script.write_text(
            "//! dep: test:leaf:1.0.0\nimport test.leaf.value\nfun main() { println(value()) }\n"
        )
        assert len(requests) == count, requests[count:]
        assert invoke(script, cache=cache).stdout == "1\n"
        assert "/repo/archives/test/leaf/1.0.0.tar.zst" in requests[count:]
        assert lock.read_text() == "keep this lock"
    finally:
        server.shutdown()
        server.server_close()
        thread.join()
    sys.stdout.buffer.write(b"static registry consumption passed\n")


if __name__ == "__main__":
    main()
