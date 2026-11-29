#!/usr/bin/env python3
"""Prepare the system Cones, runtimes and native libraries for one iOS SDK."""

import argparse
import os
import subprocess
import sys
from pathlib import Path

from build_support import ROOT
from target_catalog import IOS_TARGETS


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=IOS_TARGETS, required=True)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--binaries", type=Path, default=ROOT / "target/release")
    parser.add_argument("--build-dir", type=Path, required=True)
    parser.add_argument("--cache-dir", type=Path)
    parser.add_argument("--gn", default="gn")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 6))
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    target = args.target
    sysroot = args.sysroot.resolve()
    work = args.build_dir.resolve()
    tools = args.binaries.resolve()
    lib = sysroot / "lib" / target
    common = ["--target", target, "--jobs", str(args.jobs)]
    for script, directory, prefix, options in (
        ("build_openssl.py", "openssl", lib / "openssl", []),
        ("build_nghttp2.py", "nghttp2", lib / "nghttp2", []),
        ("build_compression.py", "compression", lib, []),
        ("build_uriparser.py", "uriparser", lib, []),
        ("build_pcre2.py", "pcre2", lib, []),
        ("build_text_backends.py", "text", lib, []),
        ("build_skia.py", "skia", lib, ["--gn", args.gn]),
    ):
        subprocess.run(
            [
                sys.executable,
                ROOT / "scripts" / script,
                *common,
                "--build-dir",
                work / directory / target,
                "--prefix",
                prefix,
                *options,
            ],
            check=True,
        )
    subprocess.run(
        [
            sys.executable,
            ROOT / "scripts/prepare_sysroot.py",
            *common,
            "--sysroot",
            sysroot,
            "--scoop",
            tools / "scoop",
            "--scoopc",
            tools / "scoopc",
            "--work-dir",
            work / "sysroot" / target,
            "--cache-dir",
            args.cache_dir or work / "cache",
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
