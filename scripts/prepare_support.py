#!/usr/bin/env python3
"""Fetch a pinned scoop-support SDK or target archive and print its extracted prefix."""

import argparse
import os
import re
import tarfile
from pathlib import Path

import release_build
from build_support import ROOT, build_lock, metadata
from build_support import SUPPORT_TAG as TAG
from download_support import download_directory, obtain
from target_catalog import (
    PROFILING_TARGETS,
    TARGETS,
    current_host,
    host_definition,
    linux_compiler_builtins,
)

RELEASE_URL = f"https://github.com/scoop-lang/scoop-support/releases/download/{TAG}"
RUNTIME_TARGETS = tuple(
    name
    for name, facts in TARGETS.items()
    if facts["os"] in ("linux", "windows") or name in PROFILING_TARGETS
)


def arguments(parser):
    parser.add_argument(
        "--support-dir",
        type=Path,
        default=os.environ.get("SCOOP_SUPPORT_DIR") or None,
        help="Use local scoop-support release archives without downloading them",
    )


def archive_path(args, component, target=None):
    directory = args.support_dir or args.download_dir / "scoop-support" / TAG
    return directory.resolve() / f"{component}-{target or args.host}.tar.xz"


def fetch(archive):
    checksums = obtain(archive.parent / "SHA256SUMS", f"{RELEASE_URL}/SHA256SUMS")
    for line in checksums.read_text(encoding="utf-8").splitlines():
        digest, name = line.split(maxsplit=1)
        if name == archive.name and re.fullmatch("[0-9a-f]{64}", digest):
            return obtain(archive, f"{RELEASE_URL}/{name}", sha256=digest)
    raise ValueError(f"No checksum for {archive.name} in {checksums}")


def required_files(component, triple):
    if component == "target":
        if TARGETS[triple]["os"] in ("linux", "windows"):
            yield from (
                "unwind/include/unwind.h",
                "unwind/lib/libunwind.a",
                "unwind/share/libunwind/LICENSE.TXT",
            )
        if builtins := linux_compiler_builtins(triple):
            yield f"unwind/lib/{builtins}"
            yield "unwind/share/compiler-rt/LICENSE.TXT"
        if triple in PROFILING_TARGETS:
            yield from ("profile/profile.a", "profile/LICENSE.TXT")
        return
    system = host_definition(triple)["system"]
    suffix = ".exe" if system == "Windows" else ""
    if component == "llvm":
        yield "bin/llvm-config" + suffix
        yield "include/llvm-c/Core.h"
        if system != "Darwin":
            yield "share/libunwind/include/unwind.h"
    else:
        yield "bin/lldb" + suffix
        yield "bin/lldb-dap" + suffix
        yield "python-version.txt"
    yield f"share/licenses/{component}/LICENSE.TXT"


def prepare(args, component, target=None):
    archive = archive_path(args, component, target)
    triple = target or args.host
    base = args.work_dir / "support" / TAG
    prefix = base / "targets" / target if target else base / triple / component
    prefix.parent.mkdir(parents=True, exist_ok=True)
    record = prefix.with_name(prefix.name + ".json")
    required = list(required_files(component, triple))
    with build_lock(prefix.with_name(prefix.name + ".lock")):
        if not archive.is_file() and args.support_dir is None:
            fetch(archive)
        inputs = metadata(archive)
        if release_build.matches(record, inputs, [prefix / name for name in required]):
            return prefix
        with release_build.stage_directory(prefix) as stage:
            with tarfile.open(archive) as package:
                package.extractall(stage, filter="data")
            for name in required:
                if not (stage / name).is_file():
                    raise ValueError(f"{archive} is missing {name}")
        release_build.save_inputs(record, inputs)
    return prefix


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    arguments(parser)
    parser.add_argument("--work-dir", type=Path, default=ROOT / "tmp/package")
    parser.add_argument("--download-dir", type=Path)
    selection = parser.add_mutually_exclusive_group()
    selection.add_argument("--debugger", action="store_true", help="Select the host LLDB SDK")
    selection.add_argument("--target", choices=RUNTIME_TARGETS, help="Select target libraries")
    args = parser.parse_args()
    host = current_host()
    if not args.target and not host:
        parser.error("a supported build host is required")
    args.host = host["rust_target"] if host else None
    args.work_dir = args.work_dir.resolve()
    args.download_dir = download_directory(args.download_dir)
    component = "target" if args.target else "lldb" if args.debugger else "llvm"
    print(prepare(args, component, args.target))


if __name__ == "__main__":
    main()
