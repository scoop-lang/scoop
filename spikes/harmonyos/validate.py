#!/usr/bin/env python3
"""Experiment with Scoop's existing AAPCS64 backend and an OHOS native SDK."""

import argparse
import json
import os
import shlex
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SPIKE = Path(__file__).resolve().parent
# This is an experimental artifact identity, not an advertised OHOS target.
TARGET = "aarch64-unknown-linux-musl"


class Validation:
    def __init__(self, args):
        self.work = args.work_dir.resolve()
        self.logs = self.work / "logs"
        self.logs.mkdir(parents=True, exist_ok=True)
        self.sdk = args.sdk_root.resolve()
        self.native = self.sdk / "native"
        self.tools = args.tools_dir.resolve()
        self.environment = dict(os.environ, LLVM_SYS_221_PREFIX=str(args.llvm_prefix.resolve()))
        self.hdc = [self.sdk / "toolchains/hdc", "-t", args.device]
        self.remote = "/data/local/tmp/scoop-harmonyos-validation"
        self.sysroot = self.work / "sysroot"
        self.compiler = self.work / "ohos-clang"
        self.results = {}

    def run(self, name, command, *, required=True):
        command = [str(value) for value in command]
        print(name, flush=True)
        result = subprocess.run(
            command,
            env=self.environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=600,
            check=False,
        )
        log = self.logs / f"{name}.log"
        log.write_text(shlex.join(command) + "\n" + result.stdout)
        if required and result.returncode:
            raise RuntimeError(
                f"{name} failed ({result.returncode}); see {log}\n{result.stdout[-4000:]}"
            )
        return result

    def prepare(self):
        self.sysroot.mkdir(exist_ok=True)
        for name in ("src", "vendor", "include"):
            destination = self.sysroot / name
            if not destination.exists():
                destination.symlink_to(ROOT / "sysroot" / name, target_is_directory=True)
        (self.sysroot / "lib" / TARGET).mkdir(parents=True, exist_ok=True)
        self.compiler.write_text(
            "#!/usr/bin/env python3\nimport os\nimport sys\n"
            "# Only this experiment substitutes the native target.\n"
            'args = [arg for arg in sys.argv[1:] if not arg.startswith("--target=")]\n'
            f"os.execv({str(self.native / 'llvm/bin/clang')!r}, "
            f"['clang', '--target=aarch64-linux-ohos', '-fno-emulated-tls', "
            f"{'--sysroot=' + str(self.native / 'sysroot')!r}, *args])\n"
        )
        self.compiler.chmod(0o755)
        resource = self.run(
            "clang-resource", [self.native / "llvm/bin/clang", "--print-resource-dir"]
        ).stdout.strip()
        for name, source in {
            "lib/libunwind.a": self.native / "llvm/lib/aarch64-linux-ohos/libunwind.a",
            "lib/libclang_rt.builtins-aarch64.a": Path(resource)
            / "lib/aarch64-linux-ohos/libclang_rt.builtins.a",
            "include/unwind.h": Path(resource) / "include/unwind.h",
        }.items():
            destination = self.work / "unwind" / name
            destination.parent.mkdir(parents=True, exist_ok=True)
            if not destination.exists():
                destination.symlink_to(source)
        for name, command in (
            ("device-kernel", [*self.hdc, "shell", "uname -a"]),
            ("device-system", [*self.hdc, "shell", "param get const.ohos.fullname"]),
            ("device-distribution", [*self.hdc, "shell", "param get const.product.os.dist.name"]),
            ("compiler-version", [self.tools / "scoopc", "--version"]),
            ("native-version", [self.native / "llvm/bin/clang", "--version"]),
        ):
            self.results[name] = self.run(name, command).stdout.strip()
        self.run("device-directory", [*self.hdc, "shell", f"mkdir -p {self.remote}"])

    def options(self, name, *, profile="release"):
        return [
            "--profile",
            profile,
            "--target",
            TARGET,
            "--sysroot",
            self.sysroot,
            "--scoopc",
            self.tools / "scoopc",
            "--cc",
            self.compiler,
            "--native-sysroot",
            self.native / "sysroot",
            "--cache-dir",
            self.work / "cache",
            "--target-dir",
            self.work / "target" / name,
            "--lockfile",
            self.work / f"{name}.lock",
        ]

    def build(self, name, source, *, extra=(), profile="release", mode="dynamic", tests=False):
        result = self.run(
            "build-" + name,
            [
                self.tools / "scoop",
                "test" if tests else "build",
                source,
                *self.options(name, profile=profile),
                "--runtime-root",
                ROOT / "runtime",
                "--unwind-prefix",
                self.work / "unwind",
                "--link-mode",
                mode,
                "--message-format",
                "json",
                *(["--no-run"] if tests else ["-o", self.work / name]),
                *extra,
            ],
        )
        records = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
        return next(record for record in reversed(records) if "output" in record)

    def execute(self, name, executable, *, arguments=(), variables=(), expected=None):
        remote = self.remote + "/" + name
        self.run("send-" + name, [*self.hdc, "file", "send", executable, remote])
        self.run("chmod-" + name, [*self.hdc, "shell", "chmod 755 " + shlex.quote(remote)])
        command = shlex.join(["env", *variables, remote, *arguments])
        result = self.run(
            "run-" + name,
            [
                *self.hdc,
                "shell",
                command + '; scoop_status=$?; printf "\\n__SCOOP_EXIT__=%s\\n" "$scoop_status"',
            ],
        )
        # hdc can exit successfully even when the remote program fails.
        output, marker, status = result.stdout.rpartition("\n__SCOOP_EXIT__=")
        if not marker or status.strip() != "0":
            raise RuntimeError(f"{name} failed on the device:\n{result.stdout}")
        if expected is not None and output != expected:
            raise RuntimeError(f"{name}: unexpected output {output!r}")
        self.results[name] = "passed"
        return output

    def native_baseline(self):
        for name, flags in (("native-default-tls", []), ("native-elf-tls", ["-fno-emulated-tls"])):
            executable = self.work / name
            self.run(
                "build-" + name,
                [
                    self.native / "llvm/bin/clang",
                    "--target=aarch64-linux-ohos",
                    "--sysroot=" + str(self.native / "sysroot"),
                    "-std=c11",
                    "-O2",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-pthread",
                    *flags,
                    SPIKE / "native.c",
                    "-o",
                    executable,
                ],
            )
            self.execute(name, executable, expected="OHOS C baseline: TLS and pthread passed\n")

    def libraries(self):
        for name in ("scoop.core", "scoop.std", "scoop.test"):
            self.run(
                "build-" + name,
                [
                    self.tools / "scoop",
                    "build",
                    ROOT / "sysroot/src" / name,
                    *self.options(name),
                    "-o",
                    self.sysroot / "lib" / TARGET / f"{name}.slib",
                ],
            )

    def smoke_and_abi(self):
        for mode in ("dynamic", "static"):
            name = "smoke-" + mode
            try:
                product = self.build(name, SPIKE / "smoke", mode=mode)
            except RuntimeError:
                if mode != "static":
                    raise
                self.results[name] = {
                    "status": "build failed",
                    "log": f"logs/build-{name}.log",
                }
                print("Static link failed; recording the diagnostic and continuing dynamic tests.")
                continue
            self.run(
                "elf-" + name,
                [self.native / "llvm/bin/llvm-readelf", "-h", "-l", "-d", product["output"]],
            )
            self.execute(
                name,
                product["output"],
                arguments=("鸿蒙", "hello world"),
                expected="Scoop on HarmonyOS\nUTF-8 argv, GC, catch and finally passed\n",
            )
        source = ROOT / "tests/fixtures/compiler-correctness/direct-c/linux-aapcs64/program"
        for profile in ("debug", "release"):
            name = "aapcs64-" + profile
            product = self.build(name, source, profile=profile)
            self.execute(name, product["output"], expected="Linux AAPCS64 arguments passed\n")

    def gc_cases(self):
        fixture = ROOT / "tests/fixtures/gc-correctness/native/tls-threads"
        native = self.work / "native"
        native.mkdir(exist_ok=True)
        self.run(
            "compile-callback",
            [
                self.compiler,
                "-std=c11",
                "-O2",
                "-pthread",
                "-c",
                fixture / "native.c",
                "-o",
                native / "callback.o",
            ],
        )
        self.run(
            "archive-callback",
            [
                self.native / "llvm/bin/llvm-ar",
                "rcs",
                native / "libfixture_native.a",
                native / "callback.o",
            ],
        )
        cases = [
            (
                "tls-callback",
                fixture / "consumer",
                (fixture / "expected.stdout").read_text(),
                ["--library-path", native],
            ),
            (
                "coroutine-gc",
                ROOT / "tests/fixtures/language/coroutines/gc-across-suspension.scoop",
                "suspended\ncollected\nmiddle-alive\nbundle-alive\nnode-alive\ntask-alive\nnode-alive\nbundle-alive\nbundle-alive\nnode-alive\n42\n",
                [],
            ),
        ]
        for name, source, expected, extra in cases:
            product = self.build(name, source, extra=["--enable-gc-stress", *extra])
            for suffix, variables in (("normal", []), ("moving", ["SCOOP_GC_STRESS_MOVE=1"])):
                self.execute(
                    name + "-" + suffix, product["output"], variables=variables, expected=expected
                )

    def core_tests(self):
        product = self.build(
            "core-tests", ROOT / "sysroot/src/scoop.core/consumer-tests", tests=True
        )
        remote_events = self.remote + "/core-events"
        self.run("core-events-directory", [*self.hdc, "shell", "mkdir -p " + remote_events])
        self.execute(
            "core-tests", product["output"], variables=["SCOOP_TEST_RUN_DIR=" + remote_events]
        )
        events_file = self.logs / "core-events.jsonl"
        self.run(
            "receive-core-events",
            [*self.hdc, "file", "recv", remote_events + "/events.jsonl", events_file],
        )
        events = [json.loads(line) for line in events_file.read_text().splitlines()]
        completed = [event for event in events if event["event"] == "end"]
        expected = sum(
            case["ignore_reason"] is None
            for container in product["test_directory"]["containers"]
            for case in container["cases"]
        )
        if (
            not events
            or events[-1]["event"] != "complete"
            or len(completed) != expected
            or any(event["failures"] for event in completed)
        ):
            raise RuntimeError(
                f"core test events did not confirm all {expected} cases; see {events_file}"
            )
        self.results["core-tests"] = {"passed": len(completed)}

    def platform_probe(self):
        name = "scoop.platform"
        result = self.run(
            "probe-platform",
            [
                self.tools / "scoop",
                "build",
                ROOT / "sysroot/src" / name,
                *self.options(name),
                "-o",
                self.sysroot / "lib" / TARGET / f"{name}.slib",
            ],
            required=False,
        )
        self.results["platform-library"] = (
            "built" if result.returncode == 0 else "build failed; see logs/probe-platform.log"
        )
        if result.returncode:
            print(result.stdout[-2000:])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--sdk-root",
        type=Path,
        default=Path.home() / "repos/command-line-tools/sdk/default/openharmony",
    )
    parser.add_argument("--llvm-prefix", type=Path, required=True)
    parser.add_argument("--tools-dir", type=Path, default=ROOT / "target/release")
    parser.add_argument(
        "--work-dir",
        type=Path,
        required=True,
        help="Keep build outputs and logs outside the checkout",
    )
    parser.add_argument(
        "--device", required=True, help="An ARM64 target listed by hdc list targets"
    )
    validation = Validation(parser.parse_args())
    validation.prepare()
    validation.native_baseline()
    validation.libraries()
    validation.smoke_and_abi()
    validation.gc_cases()
    validation.core_tests()
    validation.platform_probe()
    summary = json.dumps(validation.results, ensure_ascii=False, indent=2) + "\n"
    (validation.work / "results.json").write_text(summary)
    print(summary)


if __name__ == "__main__":
    main()
