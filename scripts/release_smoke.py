#!/usr/bin/env python3
"""Install release archives and exercise the native tools and target applications."""

import argparse
import json
import os
import re
import subprocess
import tarfile
import tomllib
from pathlib import Path, PurePosixPath

from build_support import ROOT
from release_mingw import MINGW_TARGETS, PROBE_C, check_pe, registry_probe
from target_catalog import HMOS_TARGET, TARGETS, WASM_GC, current_host, host_definition


def smoke_targets(host, available):
    """Select link and execution coverage independently of the installable list."""
    definition = host_definition(host)
    local = set(definition["distribution_targets"])
    link = [t for t in available if t in local or t in MINGW_TARGETS]
    execute = {
        t
        for t in link
        if t in local
        and TARGETS[t]["os"] not in ("ios", "hmos")
        and (definition["system"] != "Darwin" or t == definition["default_target"])
    }
    return link, execute


def check_host_archive(names, component, windows):
    if any(name.endswith(".slib") or name.startswith("./docs/") for name in names):
        raise SystemExit(f"{component} must not contain slibs or generated API documentation")
    directory = PurePosixPath("libexec/scoop/commands")
    pattern = "scoop-*.exe" if windows else "scoop-*"
    commands = {
        path.name
        for path in map(PurePosixPath, names)
        if path.parent == directory and path.match(pattern)
    }
    suffix = ".exe" if windows else ""
    if commands != {name + suffix for name in ("scoop-api", "scoop-bundle", "scoop-pgo")}:
        raise SystemExit(f"Unexpected bundled subcommands in {component}: {sorted(commands)}")


def check_macho(binary, target, release):
    facts = TARGETS[target]
    arch = "arm64" if facts["arch"] == "aarch64" else facts["arch"]
    platform = (
        "MACOS"
        if facts["os"] == "darwin"
        else ("IOSSIMULATOR" if facts["env"] == "simulator" else "IOS")
    )
    minimum = release["targets"][target]["minimum_os"]
    subprocess.run(["lipo", "-verify_arch", arch, binary], check=True)
    header = subprocess.check_output(["xcrun", "vtool", "-show-build", binary], text=True)
    fields = [line.split() for line in header.splitlines()]
    if ["platform", platform] not in fields or ["minos", minimum] not in fields:
        raise ValueError(f"Expected {platform} {minimum} for {target}: {header}")


def check_elf(installed, binary, target):
    readobj = (
        installed / "libexec/llvm/bin" / ("llvm-readobj.exe" if os.name == "nt" else "llvm-readobj")
    )
    header = subprocess.check_output(
        [readobj, "--file-header", "--program-headers", binary], text=True
    )
    if f"Arch: {TARGETS[target]['arch']}\n" not in header or "Format: elf64-" not in header:
        raise ValueError(f"Expected a 64-bit ELF for {target}: {binary}")
    if TARGETS[target]["env"] == "musl" and "PT_INTERP" in header:
        raise ValueError(f"Expected a static musl executable: {binary}")


def check_bundle(driver, program, default, jobs):
    # Selecting a real member exercises both driver lookup and the PM protocol.
    command = [driver, "bundle", program, "--offline", "--message-format", "json", "-j", jobs]
    if TARGETS[default]["os"] != "darwin":
        # No native installer tools are needed to diagnose the missing project table.
        result = subprocess.run(command, capture_output=True, text=True)
        error = json.loads(result.stdout)
        if (
            result.returncode != 1
            or error.get("kind") != "bundle-error"
            or "[tool.bundle]" not in error.get("message", "")
        ):
            raise ValueError(f"Unexpected bundle project result: {result.stdout}{result.stderr}")
        return
    record = json.loads(subprocess.check_output([*command, "--format", "app"], text=True))
    if record["kind"] != "bundle" or record["target"] != default:
        raise ValueError(f"Unexpected macOS bundle: {record}")
    binary = Path(record["output"]) / "Contents/MacOS/hello"
    if subprocess.check_output([binary], text=True).strip() != "Scoop release smoke":
        raise ValueError("Unexpected output from the bundled application")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--host", default=current_host()["rust_target"])
    parser.add_argument("--jobs", default="4")
    parser.add_argument(
        "--regex-version",
        help="Also build the registry and Windows FFI probe for this scoop.regex version",
    )
    args = parser.parse_args()
    dist = args.dist.resolve()
    manifest = tomllib.loads((dist / "manifest.toml").read_text(encoding="utf-8"))
    host = args.host
    installed = args.work_dir.resolve() / "install root"
    windows = os.name == "nt"
    installed.mkdir(parents=True, exist_ok=True)
    component = manifest["hosts"][host]["toolchain"]
    with tarfile.open(dist / manifest["archives"][component]["path"]) as package:
        check_host_archive(package.getnames(), component, windows)
        package.extractall(installed, filter="data")
    info = tomllib.loads((installed / "share/scoop/toolchain.toml").read_text(encoding="utf-8"))
    available = manifest["hosts"][host]["targets"]
    link, execute = smoke_targets(host, available)
    ios_targets = [t for t in link if TARGETS[t]["os"] == "ios"]
    hmos_targets = [HMOS_TARGET] if HMOS_TARGET in link else []
    desktop = [t for t in link if TARGETS[t]["os"] not in ("ios", "hmos")]
    for target in available:
        component = manifest["targets"][target]["target"]
        with tarfile.open(dist / manifest["archives"][component]["path"]) as package:
            package.extractall(installed, filter="data")
        for name in info["targets"][target]["cones"]:
            library = installed / "lib" / target / f"{name}.slib"
            if not library.is_file():
                raise ValueError(f"Missing declared toolchain library: {library}")
    release = tomllib.loads((ROOT / "scripts/release.toml").read_text(encoding="utf-8"))
    clang = installed / "libexec/llvm/bin" / ("clang.exe" if windows else "clang")
    actual = subprocess.check_output([clang, "--version"], text=True).splitlines()[0]
    if ("clang version " + release["llvm"]) not in actual:
        raise SystemExit(f"Bundled LLVM mismatch: expected {release['llvm']}, found {actual}")
    post_install = (
        ["pwsh", "-NoProfile", "-File", str(installed / "post-install.ps1")]
        if windows
        else ["sh", str(installed / "post-install.sh")]
    )
    subprocess.run([*post_install, "--all-targets"], check=True)
    default = manifest["hosts"][host]["default-target"]
    program = installed.parent / "hello"
    (program / "src").mkdir(parents=True, exist_ok=True)
    (program / "Cone.toml").write_text(
        'schema = 1\n[cone]\ngroup = "dev.probe"\nname = "hello"\nversion = "0.1.0"\nkind = "executable"\n'
        '[[native.sources]]\npath = "probe.c"\n'
        + (
            '[tool.bundle]\nschema = 1\nidentifier = "dev.probe.hello"\n'
            if TARGETS[default]["os"] == "darwin"
            else ""
        )
    )
    (program / "probe.c").write_text(PROBE_C, encoding="utf-8")
    (program / "src/main.scoop").write_text(
        'package dev.probe\n@Extern(name = "smoke_value")\nprivate fun smokeValue(): Int\n'
        '@Unsafe fun main() { if (smokeValue() == 42) println("Scoop release smoke") }\n'
    )
    driver = installed / "bin" / ("sco.exe" if windows else "scoop")
    build = [driver, "build", "--jobs", args.jobs]
    selection = [] if default == host_definition(host)["default_target"] else ["--target", default]
    api = json.loads(
        subprocess.check_output(
            [driver, "api", "search", "String", "--limit", "1", "--format", "json", *selection]
        )
    )
    if not api["items"] or api["target"] != default:
        raise ValueError("The packaged API command could not read the default target's site")
    plan = (installed / "share/scoop/install/targets.list").read_text().splitlines()
    if (
        list(info["targets"]) != plan
        or info["default_target"] != plan[0]
        or not set(available).issubset(plan)
    ):
        raise ValueError(f"Host metadata does not cover {host}'s manifest targets")
    lsp = installed / "bin" / ("scoop-lsp.exe" if windows else "scoop-lsp")
    requests = [
        {"id": 1, "method": "initialize", "params": {"capabilities": {}}},
        {"id": 2, "method": "shutdown", "params": None},
        {"method": "exit"},
    ]
    frames = []
    for request in requests:
        body = json.dumps({"jsonrpc": "2.0", **request}).encode()
        frames.append(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    response = subprocess.run(
        [lsp], input=b"".join(frames), capture_output=True, check=True, timeout=30
    )
    if b'"capabilities"' not in response.stdout:
        raise ValueError(f"Missing LSP initialize result: {response.stdout!r}")
    debugger = installed / "bin" / ("scoop-lldb.exe" if windows else "scoop-lldb")
    debugger_version = subprocess.check_output(
        [
            debugger,
            "--batch",
            "-o",
            "script import lldb, scoop_lldb; print(lldb.SBDebugger.GetVersionString())",
        ],
        text=True,
    )
    if not any(
        line.startswith("lldb version " + release["llvm"]) for line in debugger_version.splitlines()
    ):
        raise ValueError(
            f"Unexpected version from the bundled LLDB Python module: {debugger_version}"
        )
    if WASM_GC in available:
        host_module = installed / "lib" / WASM_GC / "host.mjs"
        if not host_module.is_file():
            raise ValueError(f"Missing {host_module}")
        source = installed.parent / "wasm-probe.scoop"
        source.write_text('fun main() { println("Scoop release smoke") }\n', encoding="utf-8")
        module = source.with_suffix(".wasm")
        subprocess.run([*build, source, "--release", "--target", WASM_GC, "-o", module], check=True)
        if module.read_bytes()[:4] != b"\0asm":
            raise ValueError("Missing Wasm module")
        api = json.loads(
            subprocess.check_output(
                [
                    driver,
                    "api",
                    "search",
                    "String",
                    "--limit",
                    "1",
                    "--format",
                    "json",
                    "--target",
                    WASM_GC,
                ]
            )
        )
        if not api["items"] or api["target"] != WASM_GC:
            raise ValueError("Cannot read installed Wasm GC API")
    for target in hmos_targets:
        library = installed.parent / "libscoop_app.so"
        subprocess.run(
            [
                *build,
                (ROOT / "tests/hmos-native-app/cone").resolve(),
                "--release",
                "--target",
                target,
                "--sysroot",
                installed,
                "--lockfile",
                installed.parent / f"{target}.lock",
                "--target-dir",
                installed.parent / "hmos-build",
                "--soname",
                "libscoop_app.so",
                "-o",
                library,
            ],
            cwd=installed.parent,
            check=True,
        )
        check_elf(installed, library, target)
        llvm = installed / "libexec/llvm/bin"
        suffix = ".exe" if windows else ""
        symbols = subprocess.check_output(
            [
                llvm / ("llvm-nm" + suffix),
                "--dynamic",
                "--defined-only",
                library,
            ],
            text=True,
        )
        if {line.split()[-1] for line in symbols.splitlines()} != {"scoop_app_init"}:
            raise SystemExit(f"Unexpected HMOS exports: {symbols}")
        dynamic = subprocess.check_output(
            [
                llvm / ("llvm-readobj" + suffix),
                "--elf-output-style=GNU",
                "--dynamic-table",
                library,
            ],
            text=True,
        )
        if re.findall(r"\(NEEDED\).*\[(.*)\]", dynamic) != ["libc.so"] or re.findall(
            r"\(RUNPATH\).*\[(.*)\]", dynamic
        ) != ["$ORIGIN"]:
            raise SystemExit(f"Unexpected HMOS runtime dependencies: {dynamic}")
    for target in ios_targets:
        subprocess.run(
            [
                *build,
                (ROOT / "tests/ios-native-app/cone").resolve(),
                "--release",
                "--target",
                target,
                "--sysroot",
                installed,
                "--lockfile",
                installed.parent / f"{target}.lock",
                "--target-dir",
                installed.parent / "ios-build",
                "--install-name",
                "@rpath/ScoopProbe.framework/ScoopProbe",
                "-o",
                installed.parent / f"ScoopProbe-{target}",
            ],
            cwd=installed.parent,
            check=True,
        )
        check_macho(installed.parent / f"ScoopProbe-{target}", target, release)
    for target in desktop:
        options = ["--offline", "--release", "--target", target, "--sysroot", str(installed)]
        pe = TARGETS[target]["os"] == "windows"
        binary = installed.parent / (f"hello-{target}.exe" if pe else f"hello-{target}")
        subprocess.run([*build, program, *options, "-o", binary], cwd=installed.parent, check=True)
        if pe:
            check_pe(installed, target, binary)
        elif TARGETS[target]["os"] == "darwin":
            check_macho(binary, target, release)
        elif TARGETS[target]["os"] == "linux":
            check_elf(installed, binary, target)
        if target not in execute:
            continue
        if subprocess.check_output([binary], text=True).strip() != "Scoop release smoke":
            raise SystemExit(f"Unexpected program output for {target}")
        if TARGETS[target]["env"] == "musl":
            pie = installed.parent / f"hello-{target}-dynamic"
            subprocess.run(
                [*build, program, *options, "--link-mode", "dynamic", "-o", pie],
                cwd=installed.parent,
                check=True,
            )
            headers = subprocess.check_output(["readelf", "-Wld", pie], text=True)
            loader = f"/lib/ld-musl-{TARGETS[target]['arch']}.so.1"
            if loader not in headers or "[libc.so]" not in headers:
                raise SystemExit(f"Expected {loader} and libc.so in {pie}")
            if subprocess.check_output([pie], text=True).strip() != "Scoop release smoke":
                raise SystemExit(f"Unexpected output from the dynamic musl program for {target}")
    if default in execute:
        check_bundle(driver, program, default, args.jobs)
    if args.regex_version and (mingw := [t for t in desktop if t in MINGW_TARGETS]):
        registry_probe(installed, installed.parent / "cross", mingw, version=args.regex_version)
    if not (installed / "docs/index.html").is_file():
        raise SystemExit("Post-install did not generate API documentation")


if __name__ == "__main__":
    main()
