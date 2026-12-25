"""Install the five shared ILP32 packages and exercise their actual commands."""

import json
import os
import re
import select
import shutil
import subprocess
import tarfile
import tempfile
import time
import tomllib
from pathlib import Path

import explicit_sdk
import package_manifest
from build_support import ROOT
from download_support import download_directory, obtain
from target_catalog import (
    ANDROID_TARGET,
    ARMHF_TARGETS,
    EXPLICIT_PRODUCER,
    EXPLICIT_TARGETS,
    WASI_TARGETS,
)

SCOOPUP = {
    "aarch64-apple-darwin": "63adcdb0600dbb2de4fac8ea13ab689ca43b311b5526d4bbfcbf167ab7720e09",
    "aarch64-unknown-linux-gnu": "57aa12040990430b118489f438f9b3ca22f284b59f0ab30a9f3406ca6600e568",
    "x86_64-pc-windows-gnullvm": "43370b561949f72b551a024b4d87bec8bfbe39a9f7cccf4100a3b60ca3b6e640",
    "x86_64-unknown-linux-gnu": "904d479d6fa09f9b2982ab4ef9e472d62f7e273b1fa01c61d5d6efca58ca0a97",
}
RUNNERS = [
    (
        "wasmtime",
        "52.0.0",
        "wasmtime-v52.0.0-x86_64-linux.tar.xz",
        "40b9eea23f28010d0de957433dd90bb55e00f985a130b96eb4c4255c8328dab7",
    ),
    (
        "wasm-tools",
        "1.264.0",
        "wasm-tools-1.264.0-x86_64-linux.tar.gz",
        "cd8f0476b2cf39b5ea938b1617cfd26b288323049ba623db111b49da718fd4a1",
    ),
]
PROBE = ROOT / "tests/explicit-frames/command"
CORE = ROOT / "sysroot/src/scoop.core/consumer-tests"


def install_runners(downloads, directory):
    for name, version, archive, digest in RUNNERS:
        path = obtain(
            downloads / archive,
            f"https://github.com/bytecodealliance/{name}/releases/download/v{version}/{archive}",
            sha256=digest,
        )
        with tarfile.open(path) as package:
            explicit_sdk.copy_member(
                package, f"{archive.split('.tar.')[0]}/{name}", directory / name
            )
        (directory / name).chmod(0o755)
    os.environ["PATH"] = str(directory) + os.pathsep + os.environ["PATH"]


def check_arm(driver, binary, target, *, dynamic):
    tool = driver.parent.parent / "libexec/llvm/bin" / ("llvm-readobj" + driver.suffix)
    text = subprocess.check_output(
        [tool, "--file-headers", "--arch-specific", "--program-headers", binary], text=True
    )
    if not all(key in text for key in ("EM_ARM", "elf32-littlearm", "AAPCS VFP", "0x5000400")):
        raise ValueError(f"{target}: expected EABI5 hard-float ELF32: {text[:1400]}")
    if dynamic:
        interp = (
            b"/lib/ld-linux-armhf.so.3"
            if target.endswith("gnueabihf")
            else b"/lib/ld-musl-armhf.so.1"
        )
        if (
            "PT_INTERP" not in text
            or "SharedObject" not in text
            or interp + b"\0" not in binary.read_bytes()
        ):
            raise ValueError(f"{target}: expected PIE with {interp!r}")
    elif "PT_INTERP" in text or "PT_DYNAMIC" in text:
        raise ValueError(f"{target}: expected static musl")


def check_wasi(binary, target, execute):
    with binary.open("rb") as source:
        header = source.read(8)
    preview = target[-1]
    expected = b"\0asm\x01\0\0\0" if preview == "1" else b"\0asm\x0d\0\x01\0"
    if header != expected:
        raise ValueError(f"{target}: wrong Wasm encoding {header!r}")
    if not execute:
        return
    features = ["-f", "cm-threading"] if preview == "3" else []
    subprocess.run(["wasm-tools", "validate", *features, binary], check=True)
    if preview == "1":
        text = subprocess.check_output(["wasm-tools", "print", "--skeleton", binary], text=True)
        if '(export "_start" (func ' not in text:
            raise ValueError(f"{target}: missing _start")
    else:
        wit = subprocess.check_output(["wasm-tools", "component", "wit", binary], text=True)
        expected_version = f"0.{preview}."
        imports = re.findall(r"import wasi:[^@]+@([^;]+);", wit)
        if (
            not re.search(rf"export wasi:cli/run@0\.{preview}\.\d+;", wit)
            or not imports
            or any(not v.startswith(expected_version) for v in imports)
        ):
            raise ValueError(f"{target}: expected WASI {expected_version}x command: {wit[:1200]}")


def result(command):
    run = subprocess.run([*command, "--message-format", "json"], stderr=subprocess.PIPE, text=True)
    if run.returncode:
        raise RuntimeError(f"{command} failed: {run.stderr[-2400:]}")
    records = [json.loads(line) for line in run.stderr.splitlines()]
    return next(record for record in records if record["kind"] == "executable")


def reject(command, expected):
    proc = subprocess.run(command, stderr=subprocess.PIPE, text=True)
    if proc.returncode == 0 or expected not in proc.stderr:
        raise ValueError(f"expected {expected} in failed command: {proc.stderr[-1500:]}")


def run_wasi(command):
    # Wait for a flushed guest marker before supplying stdin. On P3 this
    # forces the read to suspend before the moving collection and throw.
    with subprocess.Popen(
        [*command, "--", "retained"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        env={**os.environ, "SCOOP_GC_STRESS_MOVE": "1"},
    ) as child:
        try:
            if (
                not select.select([child.stdout], [], [], 300)[0]
                or child.stdout.readline() != b"ready\n"
            ):
                raise RuntimeError("the command did not reach its input operation")
            time.sleep(0.25)
            output, _ = child.communicate(b"A", timeout=90)
        finally:
            if child.poll() is None:
                child.kill()
        if child.returncode or output != b"retained\nresumed\n":
            raise RuntimeError(f"incorrect resumed command: {child.returncode}, {output!r}")
    status = subprocess.run(
        [*command, "--", "retained", "exit"], input=b"A", stdout=subprocess.PIPE, timeout=120
    )
    if status.returncode != 7 or status.stdout != b"ready\nretained\nresumed\n":
        raise RuntimeError(f"incorrect WASI exit: {status}")


def check_target(driver, work, target, downloads, execute):
    print(f"Checking {target}", flush=True)
    wasi = target in WASI_TARGETS
    flags = ["--target", target, "--cache-dir", work / "cache"]
    if target in ARMHF_TARGETS:
        sdk = explicit_sdk.arm_sysroot(downloads, work / "armhf", target)
        flags += ["--native-sysroot", sdk]
    common = [*flags, "--offline", "--release", "--lockfile", work / "probe.lock"]
    output = ["--target-dir", work / "build"]
    subprocess.run([driver, "check", PROBE, *common], check=True)
    build = [driver, "build", PROBE, *common, *output]
    record = result(build)
    binary = Path(record["output"])
    linked = work / (target + (".wasm" if wasi else ".elf"))
    dependencies = [
        arg for dep in record["dependencies"] for arg in ("--dependency-slib", dep["path"])
    ]
    inputs = ["--root-slib", record["root"]["path"], *dependencies, "-o", linked]
    link = [driver, "link", *flags, *inputs]
    if target in ARMHF_TARGETS:
        reject([driver, "link", "--target", target, *inputs], "--native-sysroot")
        if target.endswith("musleabihf"):
            gnu = explicit_sdk.arm_sysroot(
                downloads, work / "armhf", "armv7-unknown-linux-gnueabihf"
            )
            reject(
                [driver, "link", "--target", target, "--native-sysroot", gnu, *inputs],
                "glibc headers",
            )
    elif target != "wasm32-wasip1":
        reject([*link, "--linker", work / "missing" / "wasm-component-ld"], "wasm-component-ld")
        p1 = driver.parent.parent / "lib/wasm32-wasip1/native/sysroot"
        if p1.is_dir():
            reject([*link, "--native-sysroot", p1], target)
        if target == "wasm32-wasip3":
            p2 = driver.parent.parent / "lib/wasm32-wasip2/native/sysroot"
            header = p2 / "include/wasm32-wasip2/wasi/version.h"
            if header.is_file():
                # Model P2 headers installed under the P3 directory name.
                wrong = work / "mixed-sdk"
                dest = wrong / "include/wasm32-wasip3/wasi/version.h"
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(header, dest)
                reject([*link, "--native-sysroot", wrong], "wrong WASI headers for p3")
    subprocess.run(link, check=True)
    if binary.read_bytes() != linked.read_bytes():
        raise ValueError(f"{target}: standalone link differs")
    debug = work / (target + "-debug" + (".wasm" if wasi else ".elf"))
    subprocess.run(
        [
            driver,
            "build",
            ROOT / "tests/explicit-frames/moving.scoop",
            *flags,
            *output,
            "--profile",
            "debug",
            "--offline",
            "-o",
            debug,
        ],
        check=True,
    )
    symbols = debug.with_suffix(debug.suffix + ".debug").read_bytes()
    if b".debug_info" not in symbols or (wasi and not symbols.startswith(b"\0asm\x01\0\0\0")):
        raise ValueError(f"{target}: expected separate core DWARF")
    tests = [driver, "test", PROBE, *common, *output]
    result([*tests, "--no-run"])
    if wasi:
        check_wasi(linked, target, execute)
    else:
        check_arm(driver, linked, target, dynamic=target.endswith("gnueabihf"))
        if target.endswith("musleabihf"):
            pie = work / (target + ".pie")
            subprocess.run([*build, "--link-mode", "dynamic", "-o", pie], check=True)
            check_arm(driver, pie, target, dynamic=True)
    if not execute:
        return build, record["root"]
    core = [
        driver,
        "test",
        CORE,
        *flags,
        "--offline",
        "--release",
        "--lockfile",
        work / "core.lock",
        *output,
    ]
    if wasi:
        run_wasi([driver, "run", PROBE, *common, *output, "--enable-gc-stress"])
        subprocess.run(tests, check=True)
        subprocess.run(core, check=True)
    else:
        qemu = ["qemu-arm", "-L", sdk]
        for program in [linked, pie] if target.endswith("musleabihf") else [linked]:
            data = subprocess.check_output([*qemu, program, "retained"], input=b"A", timeout=120)
            if data != b"ready\nretained\nresumed\n":
                raise ValueError(f"unexpected armhf output: {data!r}")
        suite = result([*core, "--no-run"])
        expected = sum(
            case["ignore_reason"] is None
            for container in suite["test_directory"]["containers"]
            for case in container["cases"]
        )
        with tempfile.TemporaryDirectory(dir=work) as report:
            subprocess.run(
                [*qemu, "-E", f"SCOOP_TEST_RUN_DIR={report}", suite["output"]],
                check=True,
                timeout=600,
            )
            events = (Path(report) / "events.jsonl").read_text(encoding="utf-8").splitlines()
            count = sum(json.loads(line)["event"] == "end" for line in events)
            if not expected or count != expected or json.loads(events[-1])["event"] != "complete":
                raise ValueError(f"{target}: completed {count} of {expected} core tests")
            print(f"{target}: {count} core tests passed", flush=True)
    return build, record["root"]


def smoke(dist, work, host, fragments, check_docs):
    downloads = download_directory()
    if fragments:
        # Only the hosts in this release have toolchain fragments. The
        # compiler catalog also knows local-only hosts with overlapping targets.
        manifest = package_manifest.merge(sorted(fragments.glob("manifest-*.toml")))
        manifest_file = dist / "candidate.toml"
        package_manifest.write(manifest_file, manifest)
    else:
        manifest_file = dist / "manifest.toml"
        manifest = tomllib.loads(manifest_file.read_text(encoding="utf-8"))
    targets = manifest["hosts"][host]["targets"]
    version = manifest["version"]
    name = f"scoopup-{host}" + (".exe" if os.name == "nt" else "")
    installer = obtain(
        downloads / name,
        f"https://github.com/scoop-lang/scoopup/releases/download/v0.7.0/{name}",
        sha256=SCOOPUP[host],
    )
    installer.chmod(0o755)
    execute = host == EXPLICIT_PRODUCER
    work.mkdir(parents=True, exist_ok=True)
    if execute:
        install_runners(downloads, work / "runners")
    with tempfile.TemporaryDirectory(dir=work) as temporary:
        home = Path(temporary)
        # The multicall installer dispatches by executable name.
        tool = home / ("scoopup.exe" if os.name == "nt" else "scoopup")
        shutil.copy2(installer, tool)
        up = [tool, "--home", home, "--host", host]
        subprocess.run(
            [*up, "toolchain", "install", version, "--manifest", manifest_file], check=True
        )
        root = home / "toolchains" / f"{version}-{host}"
        driver = root / "bin" / ("sco.exe" if os.name == "nt" else "scoop")
        share = root / "share/scoop"
        info = tomllib.loads((share / "toolchain.toml").read_text(encoding="utf-8"))
        plan = (share / "install/targets.list").read_text(encoding="utf-8").splitlines()
        if (
            plan != targets
            or list(info["targets"]) != targets
            or info["default_target"] != targets[0]
        ):
            raise ValueError(f"target order differs for {host}")

        def listed(*options):
            return {
                line.removesuffix(" (installed)")
                for line in subprocess.check_output(
                    [*up, "target", "list", *options], text=True
                ).splitlines()
            }

        if listed() != set(targets) or listed("--installed") != {targets[0]}:
            raise ValueError(f"incorrect initial installation for {host}")
        reuse = None
        for target in EXPLICIT_TARGETS:
            if target not in targets:
                continue
            subprocess.run([*up, "target", "add", target], check=True)
            subprocess.run([*up, "docs", "--target", target], check=True)
            check_docs(root, target)
            attempt = check_target(driver, work, target, downloads, execute)
            if reuse is None:
                reuse = attempt
        if reuse is not None:
            lock = tomllib.loads((work / "probe.lock").read_text(encoding="utf-8"))
            pairs = {(r["purpose"], r["target"]) for r in lock["resolutions"]}
            for target in set(EXPLICIT_TARGETS).intersection(targets):
                if not {("production", target), ("test", target)} <= pairs:
                    raise ValueError(f"missing target-specific lock entries for {target}")
            first, root_record = reuse
            warm = result(first)
            if warm["root"] != root_record or warm["observations"]["child_invocations"]:
                raise ValueError("returning to the original target recompiled unchanged Cones")
        # Use the real installer on case-insensitive hosts as well as tar extraction.
        if ANDROID_TARGET in targets:
            subprocess.run([*up, "target", "add", ANDROID_TARGET], check=True)
        added = {*EXPLICIT_TARGETS, ANDROID_TARGET}.intersection(targets)
        if listed("--installed") != {targets[0], *added}:
            raise ValueError("unexpected selection after adding targets")
