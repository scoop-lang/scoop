"""Build and install the standalone example reader without building the compiler."""

import argparse
import os
import shutil
from pathlib import Path

from build_external_command import build
from build_external_command import install as install_binary
from build_support import ROOT


def install(binary, sysroot):
    install_binary(binary, sysroot)
    source = ROOT / "sysroot/share/scoop/examples"
    destination = sysroot / "share/scoop/examples"
    if source.resolve() != destination.resolve():
        shutil.copytree(source, destination, dirs_exist_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument(
        "--target-dir",
        type=Path,
        default=ROOT.parent / "scoop-work/scoop-example/cargo",
    )
    args = parser.parse_args()
    binary = build("scoop-example", args.target_dir.resolve(), os.environ.copy())
    install(binary, args.sysroot.resolve())
    print(f"Installed {args.sysroot.resolve() / 'commands' / binary.name}")


if __name__ == "__main__":
    main()
