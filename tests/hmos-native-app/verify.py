#!/usr/bin/env python3
"""Build formal HMOS artifacts and run ABI/runtime checks through HDC."""

import argparse
import json
import os
import re
import shlex
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
TARGET = "aarch64-unknown-linux-ohos"


class Validation:
    def __init__(self, args):
        self.args = args
        self.work = args.work_dir.resolve()
        self.work.mkdir(parents=True, exist_ok=True)
        self.sdk = args.sdk.resolve()
        self.native = self.sdk / "native"
        self.suffix = ".exe" if os.name == "nt" else ""
        self.hdc = [self.sdk / "toolchains" / f"hdc{self.suffix}", "-t", args.device]
        self.remote = f"/data/local/tmp/scoop-hmos-native-app-{os.getpid()}"
        self.environment = dict(os.environ, LLVM_SYS_221_PREFIX=str(args.llvm.resolve()))

    def command(self, name, command, *, timeout=600):
        result = subprocess.run(
            [str(arg) for arg in command],
            env=self.environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            check=False,
        )
        (self.work / f"{name}.log").write_text(result.stdout, encoding="utf-8")
        if result.returncode:
            raise RuntimeError(f"{name}: exit {result.returncode}\n{result.stdout[-6000:]}")
        return result.stdout

    def build(self, name, source, *, profile="release", extra=(), tests=False, cache_dir=None):
        print(f"Building {name}", flush=True)
        output = self.command(
            f"build-{name}",
            [
                self.args.scoop.resolve(),
                "test" if tests else "build",
                source,
                "--profile",
                profile,
                "--target",
                TARGET,
                "--sysroot",
                self.args.sysroot.resolve(),
                "--native-sysroot",
                self.native / "sysroot",
                "--cache-dir",
                cache_dir if cache_dir is not None else self.work / "cache",
                "--target-dir",
                self.work / "target" / name,
                "--lockfile",
                self.work / f"{name}.lock",
                "--message-format",
                "json",
                *(["--no-run"] if tests else []),
                *extra,
            ],
        )
        records = [json.loads(line) for line in output.splitlines() if line.startswith("{")]
        return next(record for record in reversed(records) if "output" in record)

    def send(self, name, path):
        destination = f"{self.remote}/{name}"
        self.command(f"send-{name}", [*self.hdc, "file", "send", path, destination])
        self.command(f"chmod-{name}", [*self.hdc, "shell", f"chmod 755 {destination}"])
        return destination

    def execute(self, name, path, *, arguments=(), variables=(), expected=None):
        remote = self.send(name, path)
        command = shlex.join(["env", *variables, remote, *arguments])
        if os.name == "nt" and not command.isascii():
            # HDC's narrow Windows argv uses the system code page.
            encoded = "".join(f"\\{byte:03o}" for byte in command.encode("utf-8"))
            command = "sh -c \"$(printf '" + encoded + "')\""
        output = self.command(
            f"run-{name}",
            [
                *self.hdc,
                "shell",
                command + '; scoop_status=$?; printf "\\n__SCOOP_EXIT__=%s\\n" "$scoop_status"',
            ],
            timeout=120,
        )
        text, marker, status = output.rpartition("\n__SCOOP_EXIT__=")
        if not marker or status.strip() != "0":
            raise RuntimeError(f"{name}: device program failed\n{output}")
        if expected is not None and text != expected:
            raise RuntimeError(f"{name}: unexpected output {text!r}")
        print(f"Passed {name}", flush=True)

    def native_command(self):
        # Use the SDK compiler for the independent host side of the C ABI.
        return [
            self.native / "llvm/bin" / f"clang{self.suffix}",
            "--target=aarch64-linux-ohos",
            "--sysroot=" + str(self.native / "sysroot"),
            "-std=c11",
            "-O2",
            "-fno-emulated-tls",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pthread",
        ]

    def smoke(self):
        product = self.build("smoke", HERE / "smoke")
        self.execute(
            "smoke",
            product["output"],
            arguments=["鸿蒙", "hello world"],
            expected="Scoop on HarmonyOS\nUTF-8 argv, GC, catch and finally passed\n",
        )

    def paths(self):
        cache = self.work / ("native app 缓存 cache-" * 7) / ("native app 缓存 cache-" * 7)
        product = self.build("deep-path", HERE / "smoke", profile="debug", cache_dir=cache)
        self.execute(
            "deep-path",
            product["output"],
            arguments=["鸿蒙", "hello world"],
            expected="Scoop on HarmonyOS\nUTF-8 argv, GC, catch and finally passed\n",
        )

    def aapcs64(self):
        for profile in ("debug", "release"):
            name = f"aapcs64-{profile}"
            product = self.build(
                name,
                ROOT / "tests/fixtures/compiler-correctness/direct-c/linux-aapcs64/program",
                profile=profile,
            )
            self.execute(name, product["output"], expected="Linux AAPCS64 arguments passed\n")

    def core(self):
        product = self.build("core", ROOT / "sysroot/src/scoop.core/consumer-tests", tests=True)
        events = self.remote + "/core-events"
        self.command("core-directory", [*self.hdc, "shell", f"mkdir -p {events}"])
        self.execute("core", product["output"], variables=[f"SCOOP_TEST_RUN_DIR={events}"])
        path = self.work / "core-events.jsonl"
        self.command("receive-core", [*self.hdc, "file", "recv", events + "/events.jsonl", path])
        records = [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]
        completed = [entry for entry in records if entry["event"] == "end"]
        expected = sum(
            case["ignore_reason"] is None
            for container in product["test_directory"]["containers"]
            for case in container["cases"]
        )
        if (
            not records
            or records[-1]["event"] != "complete"
            or len(completed) != expected
            or any(entry["failures"] for entry in completed)
        ):
            raise RuntimeError(f"core: expected {expected} successful test events; see {path}")
        print(f"Passed {expected} core cases", flush=True)

    def native_app(self):
        host = self.work / "host"
        self.command(
            "compile-host",
            [
                *self.native_command(),
                "-I",
                self.args.sysroot.resolve() / "include",
                HERE / "host.c",
                "-ldl",
                "-o",
                host,
            ],
        )
        for profile in ("debug", "release"):
            name = f"native-app-{profile}"
            library = self.work / profile / "libscoop_app.so"
            product = self.build(
                name,
                HERE / "cone",
                profile=profile,
                extra=["--enable-gc-stress", "--soname", "libscoop_app.so", "-o", library],
            )
            nm = self.args.llvm.resolve() / "bin" / f"llvm-nm{self.suffix}"
            symbols = self.command(
                f"exports-{name}", [nm, "--dynamic", "--defined-only", product["output"]]
            )
            if {line.split()[-1] for line in symbols.splitlines() if line.strip()} != {
                "scoop_app_init"
            }:
                raise RuntimeError(f"{name}: unexpected exports\n{symbols}")
            readobj = self.args.llvm.resolve() / "bin" / f"llvm-readobj{self.suffix}"
            dynamic = self.command(
                f"dynamic-{name}",
                [readobj, "--elf-output-style=GNU", "--dynamic-table", product["output"]],
            )
            if (
                re.findall(r"\(NEEDED\).*\[(.*)\]", dynamic) != ["libc.so"]
                or re.findall(r"\(SONAME\).*\[(.*)\]", dynamic) != ["libscoop_app.so"]
                or re.findall(r"\(RUNPATH\).*\[(.*)\]", dynamic) != ["$ORIGIN"]
            ):
                raise RuntimeError(f"{name}: unexpected dynamic dependencies or paths\n{dynamic}")
            remote = self.send(f"{name}.so", product["output"])
            for fail in (0, 1):
                self.execute(
                    f"{name}-{fail}",
                    host,
                    arguments=[remote, str(fail)],
                    variables=["SCOOP_GC_STRESS_MOVE=1"],
                    expected="hmos-native-app-failure-ok\n" if fail else "hmos-native-app-ok\n",
                )

    def gc(self):
        fixture = ROOT / "tests/fixtures/gc-correctness/native/tls-threads"
        native = self.work / "native"
        native.mkdir(exist_ok=True)
        self.command(
            "compile-tls",
            [*self.native_command(), "-c", fixture / "native.c", "-o", native / "callback.o"],
        )
        ar = self.args.llvm.resolve() / "bin" / f"llvm-ar{self.suffix}"
        self.command(
            "archive-tls", [ar, "rcs", native / "libfixture_native.a", native / "callback.o"]
        )
        for name, source, expected, extra in (
            (
                "tls-callback",
                fixture / "consumer",
                (fixture / "expected.stdout").read_text(encoding="utf-8"),
                ["--library-path", native],
            ),
            (
                "coroutine-gc",
                ROOT / "tests/fixtures/language/coroutines/gc-across-suspension.scoop",
                "suspended\ncollected\nmiddle-alive\nbundle-alive\nnode-alive\ntask-alive\n"
                "node-alive\nbundle-alive\nbundle-alive\nnode-alive\n42\n",
                [],
            ),
        ):
            product = self.build(name, source, extra=["--enable-gc-stress", *extra])
            self.execute(
                name,
                product["output"],
                variables=["SCOOP_GC_STRESS_MOVE=1"],
                expected=expected,
            )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scoop", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--sdk", type=Path, required=True, help="OpenHarmony SDK root")
    parser.add_argument("--llvm", type=Path, required=True, help="Host LLVM 22 prefix")
    parser.add_argument("--device", required=True, help="Connected ARM64 HDC target ID")
    parser.add_argument("--work-dir", type=Path, required=True)
    cases = ("smoke", "paths", "aapcs64", "core", "native_app", "gc")
    parser.add_argument("--case", choices=cases, action="append")
    args = parser.parse_args()
    validation = Validation(args)
    validation.command("device-system", [*validation.hdc, "shell", "param get const.ohos.fullname"])
    validation.command("mkdir", [*validation.hdc, "shell", f"mkdir -p {validation.remote}"])
    try:
        for case in args.case or cases:
            getattr(validation, case)()
    finally:
        validation.command("cleanup", [*validation.hdc, "shell", f"rm -rf {validation.remote}"])


if __name__ == "__main__":
    main()
