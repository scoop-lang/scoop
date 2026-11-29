#!/usr/bin/env python3
"""Exercise a generated HAP, direct Hvigor updates and failure propagation."""

import argparse
import json
import os
import re
import shlex
import subprocess
import tempfile
import time
import zipfile
from pathlib import Path


class Validation:
    def __init__(self, args, project):
        self.args = args
        self.work = args.work_dir.resolve()
        self.project = project
        self.host = project / "hmos"
        self.environment = dict(
            os.environ,
            SCOOP_EXECUTABLE=str(args.scoop.resolve()),
            SCOOP_SYSROOT=str(args.sysroot.resolve()),
            SCOOP_HMOS_HOME=str(args.tools_root.resolve()),
        )
        self.suffix = ".exe" if os.name == "nt" else ""
        self.hdc = [
            args.tools_root.resolve() / "sdk/default/openharmony/toolchains" / f"hdc{self.suffix}",
            "-t",
            args.device,
        ]
        self.bundle = "dev.scoop.hmosvalidation"
        self.remote_layout = f"/data/local/tmp/scoop-hmos-template-{os.getpid()}.json"
        self.hap = self.host / "entry/build/default/outputs/default/entry-default-unsigned.hap"
        self.source = project / "src/app.scoop"

    def command(self, name, arguments, *, cwd=None, success=True, environment=None):
        result = subprocess.run(
            [str(value) for value in arguments],
            cwd=cwd,
            env=environment or self.environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            encoding="utf-8",
            errors="replace",
            timeout=600,
        )
        (self.work / f"{name}.log").write_text(result.stdout, encoding="utf-8")
        if (result.returncode == 0) != success:
            raise RuntimeError(
                f"{name}: unexpected exit {result.returncode}\n{result.stdout[-6000:]}"
            )
        return result.stdout

    def shell(self, name, *arguments):
        return self.command(name, [*self.hdc, "shell", shlex.join(arguments)])

    def tool(self, name, *arguments, success=True):
        print(name, flush=True)
        return self.command(name, [self.args.tool.resolve(), *arguments], success=success)

    def direct_build(self, name, profile="debug"):
        print(name, flush=True)
        tools = self.args.tools_root.resolve()
        node = tools / ("tool/node/node.exe" if os.name == "nt" else "tool/node/bin/node")
        java = (
            tools / ("tool/jre.app/Contents/Home" if os.uname().sysname == "Darwin" else "tool/jre")
            if os.name != "nt"
            else tools / "tool/jre"
        )
        environment = dict(
            self.environment, JAVA_HOME=str(java), DEVECO_SDK_HOME=str(tools / "sdk")
        )
        environment["PATH"] = os.pathsep.join(
            [str(node.parent), str(java / "bin"), environment.get("PATH", "")]
        )
        self.command(
            name,
            [
                node,
                tools / "hvigor/bin/hvigorw.js",
                "--mode",
                "module",
                "-p",
                "product=default",
                "-p",
                "module=entry@default",
                "-p",
                f"buildMode={profile}",
                "assembleHap",
                "--no-daemon",
            ],
            cwd=self.host,
            environment=environment,
        )

    def install(self, name):
        output = self.command(name + "-install", [*self.hdc, "install", "-r", self.hap])
        if "install bundle successfully" not in output:
            raise RuntimeError(output)
        self.shell(name + "-start", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")

    def layout(self):
        self.shell(
            "dump-layout", "uitest", "dumpLayout", "-p", self.remote_layout, "-b", self.bundle
        )
        local = self.work / "layout.json"
        self.command("receive-layout", [*self.hdc, "file", "recv", self.remote_layout, local])

        def nodes(node):
            yield node["attributes"]
            for child in node.get("children", []):
                yield from nodes(child)

        return list(nodes(json.loads(local.read_text(encoding="utf-8"))))

    def wait_text(self, key, expected=None):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            for node in self.layout():
                if node.get("key") == key and (
                    node.get("text") == expected if expected is not None else bool(node.get("text"))
                ):
                    return node
            time.sleep(0.25)
        raise RuntimeError(f"page did not display {key}={expected!r}; see layout.json")

    def increment(self, expected):
        button = next(node for node in self.layout() if node.get("key") == "scoop-increment")
        left, top, right, bottom = map(int, re.findall(r"\d+", button["origBounds"]))
        self.shell(
            "increment",
            "uitest",
            "uiInput",
            "click",
            str((left + right) // 2),
            str((top + bottom) // 2),
        )
        self.wait_text("scoop-count", str(expected))

    def run(self):
        self.tool("new", "new", self.project, "--group", "dev.scoop", "--name", "hmosvalidation")
        self.tool("run-debug", "run", self.project, "--device", self.args.device, "--no-sign")
        self.wait_text("scoop-count", "0")
        self.increment(1)
        self.shell("background", "uitest", "uiInput", "keyEvent", "Home")
        self.shell("foreground", "aa", "start", "-b", self.bundle, "-a", "EntryAbility")
        self.wait_text("scoop-count", "1")
        with zipfile.ZipFile(self.hap) as package:
            libraries = {name for name in package.namelist() if name.startswith("libs/")}
        if libraries != {"libs/arm64-v8a/libscoop_app.so", "libs/arm64-v8a/libscoop_bridge.so"}:
            raise RuntimeError(f"unexpected HAP native libraries: {libraries}")
        library = self.host / "entry/libs/arm64-v8a/libscoop_app.so"
        modified = library.stat().st_mtime_ns
        self.tool("build-unchanged", "build", self.project, "--no-sign")
        if library.stat().st_mtime_ns != modified:
            raise RuntimeError("unchanged Scoop library was republished")

        original = self.source.read_text(encoding="utf-8")
        self.source.write_text(
            original.replace("state.value += delta", "state.value += delta * 2"), encoding="utf-8"
        )
        self.direct_build("direct-source-change")
        self.install("source-change")
        self.wait_text("scoop-count", "0")
        self.increment(2)

        logic = self.project / "logic"
        (logic / "src").mkdir(parents=True)
        (logic / "Cone.toml").write_text(
            'schema = 1\n[cone]\ngroup = "dev.scoop"\nname = "counterlogic"\nversion = "0.1.0"\nkind = "library"\n',
            encoding="utf-8",
        )
        logic_source = logic / "src/logic.scoop"
        logic_source.write_text(
            "package dev.scoop.logic\npublic fun step(): Int = 3\n", encoding="utf-8"
        )
        manifest = self.project / "Cone.toml"
        manifest.write_text(
            manifest.read_text(encoding="utf-8")
            + '\n[dependencies]\n"dev.scoop:counterlogic" = {path = "logic"}\n',
            encoding="utf-8",
        )
        with_logic = original.replace(
            "@CLayout", "import dev.scoop.logic.step\n\n@CLayout", 1
        ).replace("state.value += delta", "state.value += delta * step()")
        self.source.write_text(with_logic, encoding="utf-8")
        self.direct_build("direct-manifest-change")
        self.install("manifest-change")
        self.wait_text("scoop-count", "0")
        self.increment(3)
        logic_source.write_text(
            "package dev.scoop.logic\npublic fun step(): Int = 4\n", encoding="utf-8"
        )
        self.direct_build("direct-dependency-change")
        self.install("dependency-change")
        self.wait_text("scoop-count", "0")
        self.increment(4)

        self.tool(
            "run-release",
            "run",
            self.project,
            "--profile",
            "release",
            "--device",
            self.args.device,
            "--no-sign",
        )
        self.wait_text("scoop-count", "0")
        self.increment(4)
        hap_modified = self.hap.stat().st_mtime_ns
        self.source.write_text(with_logic + "\nthis is not valid Scoop\n", encoding="utf-8")
        output = self.tool(
            "reject-compile-error",
            "run",
            self.project,
            "--profile",
            "release",
            "--device",
            self.args.device,
            "--no-sign",
            success=False,
        )
        if self.hap.stat().st_mtime_ns != hap_modified or "install bundle successfully" in output:
            raise RuntimeError("failed Scoop build packaged or installed a previous HAP")
        self.wait_text("scoop-count", "4")
        failing_init = with_logic.replace(
            "val state = Counter",
            "if (hostApi.cast<HostApi>().load().initialValue == 0) { throw IllegalStateException() }\n    val state = Counter",
        )
        self.source.write_text(failing_init, encoding="utf-8")
        self.direct_build("direct-init-failure", profile="release")
        self.install("init-failure")
        self.wait_text("scoop-error")
        print(
            "Passed HAP UI, source/manifest/dependency updates, cache reuse, profiles and failure paths",
            flush=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tool", type=Path, required=True)
    parser.add_argument("--scoop", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--tools-root", type=Path, required=True)
    parser.add_argument("--device", required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    args = parser.parse_args()
    args.work_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="Scoop-HMOS-", dir=args.work_dir.resolve()) as work:
        validation = Validation(args, Path(work) / "Counter App")
        try:
            validation.run()
        finally:
            validation.shell("cleanup-layout", "rm", "-f", validation.remote_layout)


if __name__ == "__main__":
    main()
