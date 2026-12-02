#!/usr/bin/env python3
"""Install release archives and exercise the native tools and target applications."""

import argparse
import json
import os
import re
import subprocess
import sys
import tarfile
import tomllib
import zipfile
from pathlib import Path

from build_support import ROOT
from target_catalog import HMOS_TARGET, TARGETS, current_host


def check_graphics(driver, lsp, installed, target):
    project = installed.parent / "graphics-consumer"
    source = project / "src/main.scoop"
    source.parent.mkdir(parents=True, exist_ok=True)
    (project / "Cone.toml").write_text(
        'schema = 1\n[cone]\ngroup = "dev.probe"\nname = "graphics-consumer"\n'
        'version = "0.1.0"\nkind = "executable"\n[dependencies]\n'
        '"scoop:scoop.graphics" = "0.1.0"\n',
        encoding="utf-8",
    )
    source.write_text(
        "package dev.probe\nimport scoop.graphics.*\n\nfun main() {\n"
        "    val surface = RasterSurface(2, 2)\n"
        "    surface.draw { canvas -> canvas.clear(Color.White) }\n"
        "    println(surface.readPixels()[0L].toInt().and(255))\n"
        "    surface.close()\n}\n",
        encoding="utf-8",
    )
    result = subprocess.check_output(
        [driver, "run", project, "--release", "--target", target, "--sysroot", installed],
        cwd=project,
        text=True,
    )
    if result.strip() != "255":
        raise ValueError(f"Unexpected offscreen pixel for {target}: {result!r}")
    definition = subprocess.check_output(
        [
            lsp,
            "query",
            "--project",
            project,
            "--sysroot",
            installed,
            "--target",
            target,
            "--format",
            "json",
            "definition",
            source,
            "--line",
            "5",
            "--column",
            "20",
        ],
        cwd=project,
        text=True,
    )
    if "/src/scoop.graphics/" not in definition.replace(chr(92), "/"):
        raise ValueError(f"Missing installed graphics source definition: {definition}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--host", default=current_host()["rust_target"])
    parser.add_argument("--jobs", default="4")
    args = parser.parse_args()
    dist = args.dist.resolve()
    manifest = tomllib.loads((dist / "manifest.toml").read_text(encoding="utf-8"))
    host = args.host
    installed = args.work_dir.resolve() / "install root"
    windows = os.name == "nt"
    installed.mkdir(parents=True, exist_ok=True)
    for component in (manifest["hosts"][host]["bin"], manifest["tools"], manifest["sources"]):
        with tarfile.open(dist / manifest["archives"][component]["path"]) as package:
            names = package.getnames()
            if any(name.endswith(".slib") or name.startswith("./docs/") for name in names):
                raise SystemExit(
                    f"{component} must not contain slibs or generated API documentation"
                )
            package.extractall(installed, filter="data")
    available = manifest["hosts"][host]["targets"]
    native_targets = [
        target for target in available if TARGETS[target]["os"] not in ("hmos", "ios")
    ]
    targets = native_targets if windows or sys.platform == "linux" else native_targets[:1]
    ios_targets = [target for target in available if TARGETS[target]["os"] == "ios"]
    hmos_targets = [HMOS_TARGET] if HMOS_TARGET in manifest["targets"] else []
    extracted = set()
    for target in [*native_targets, *ios_targets, *hmos_targets]:
        selection = manifest["targets"][target]
        for key in ("base", "gui"):
            component = selection.get(key)
            if component is None or component in extracted:
                continue
            extracted.add(component)
            path = dist / manifest["archives"][component]["path"]
            with tarfile.open(path) as package:
                names = package.getnames()
                if not any(name.endswith(".slib") for name in names):
                    raise SystemExit("Target packages must contain the prebuilt system slibs")
                if any(
                    name.startswith("./docs/")
                    or (name.endswith(".h") and (target != HMOS_TARGET or key != "base"))
                    for name in names
                ):
                    raise SystemExit(
                        "Library packages must not contain development headers or generated documentation"
                    )
                package.extractall(installed, filter="data")
        if "native" in selection:
            with tarfile.open(dist / manifest["archives"][selection["native"]]["path"]) as package:
                if any(name.endswith((".exe", ".dll")) for name in package.getnames()):
                    raise SystemExit("Target SDK packages must not contain host programs")
                package.extractall(installed, filter="data")
    release = tomllib.loads(Path("scripts/release.toml").read_text())
    clang = installed / "libexec/llvm/bin" / ("clang.exe" if windows else "clang")
    actual = subprocess.check_output([clang, "--version"], text=True).splitlines()[0]
    if ("clang version " + release["llvm"]) not in actual:
        raise SystemExit(f"Bundled LLVM mismatch: expected {release['llvm']}, found {actual}")
    post_install = (
        ["pwsh", "-NoProfile", "-File", str(installed / "post-install.ps1")]
        if windows
        else ["sh", str(installed / "post-install.sh")]
    )
    subprocess.run([*post_install, "--jobs", args.jobs], check=True)
    program = installed.parent / "hello.scoop"
    program.write_text('fun main() { println("Scoop release smoke") }\n')
    driver = installed / "bin" / ("sco.exe" if windows else "scoop")
    info = tomllib.loads((installed / "share/scoop/toolchain.toml").read_text(encoding="utf-8"))
    with zipfile.ZipFile(installed / info["vscode_extension"]) as vsix:
        if not any(name.endswith("tree-sitter-scoop.wasm") for name in vsix.namelist()):
            raise ValueError("VSIX lacks the bundled Scoop grammar")
    if not (installed / info["programming_skill"] / "SKILL.md").is_file():
        raise ValueError("Missing shared programming skill")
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
    default = manifest["hosts"][host]["default-target"]
    if "gui" in manifest["targets"][default]:
        check_graphics(driver, lsp, installed, default)
    for target in hmos_targets:
        library = installed.parent / "libscoop_app.so"
        subprocess.run(
            [
                driver,
                "build",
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
                driver,
                "build",
                (ROOT / "tests/ios-native-app/protected-data/cone").resolve(),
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
    for target in set(native_targets) - set(targets):
        binary = installed.parent / f"hello-{target}"
        subprocess.run(
            [
                driver,
                "build",
                program,
                "--release",
                "--target",
                target,
                "--sysroot",
                installed,
                "-o",
                binary,
            ],
            cwd=installed.parent,
            check=True,
        )
        subprocess.run(["lipo", "-verify_arch", TARGETS[target]["arch"], binary], check=True)
    for target in targets:
        options = ["--release", "--target", target, "--sysroot", str(installed)]
        result = subprocess.run(
            [str(driver), "run", str(program), *options],
            cwd=installed.parent,
            text=True,
            stdout=subprocess.PIPE,
            check=True,
        )
        if result.stdout.strip() != "Scoop release smoke":
            raise SystemExit(f"Unexpected program output for {target}: {result.stdout!r}")
        if TARGETS[target]["env"] == "musl":
            pie = installed.parent / f"hello-{target}-dynamic"
            subprocess.run(
                [driver, "build", program, *options, "--link-mode", "dynamic", "-o", pie],
                cwd=installed.parent,
                check=True,
            )
            headers = subprocess.check_output(["readelf", "-Wld", pie], text=True)
            loader = f"/lib/ld-musl-{TARGETS[target]['arch']}.so.1"
            if loader not in headers or "[libc.so]" not in headers:
                raise SystemExit(f"Expected {loader} and libc.so in {pie}")
            if subprocess.check_output([pie], text=True).strip() != "Scoop release smoke":
                raise SystemExit(f"Unexpected output from the dynamic musl program for {target}")
    if not (installed / "docs/index.html").is_file():
        raise SystemExit("Post-install did not generate API documentation")


if __name__ == "__main__":
    main()
