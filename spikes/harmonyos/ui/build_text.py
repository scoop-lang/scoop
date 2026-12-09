#!/usr/bin/env python3
"""Build the existing Rust text backend for Rust's OHOS target."""

import argparse
import json
import os
import shutil
import subprocess
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", required=True, type=Path)
    args = parser.parse_args()
    work = args.work_dir.resolve()
    vendor = work / "rust-vendor"
    if not vendor.exists():
        with tarfile.open(
            ROOT / "sysroot/libraries/base/vendor/text_backend/crates.tar.gz"
        ) as archive:
            archive.extractall(vendor, filter="data")
    environment = dict(
        os.environ, CARGO_TARGET_DIR=str(work / "rust-text"), CARGO_CACHE_RUSTC_INFO="0"
    )
    subprocess.run(
        [
            "cargo",
            "--config",
            'source.crates-io.replace-with="scoop-vendor"',
            "--config",
            "source.scoop-vendor.directory=" + json.dumps(str(vendor / "crates")),
            "rustc",
            "--manifest-path",
            str(ROOT / "sysroot/native/text_backend/Cargo.toml"),
            "--locked",
            "--offline",
            "--lib",
            "--release",
            "--target",
            "aarch64-unknown-linux-ohos",
            "--",
            "--print=native-static-libs",
        ],
        env=environment,
        check=True,
    )
    destination = work / "sysroot/lib/aarch64-unknown-linux-musl"
    destination.mkdir(parents=True, exist_ok=True)
    shutil.copy2(
        work / "rust-text/aarch64-unknown-linux-ohos/release/libscoop_text_backend.a",
        destination / "libscoop_text_backend.a",
    )


if __name__ == "__main__":
    main()
