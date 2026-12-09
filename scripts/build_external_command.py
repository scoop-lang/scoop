"""Build and install a standalone Scoop external command."""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

from build_support import ROOT
from target_catalog import host_definition


def build(name, target_dir, environment=None):
    environment = os.environ.copy() if environment is None else environment
    subprocess.run(
        [
            "cargo",
            "build",
            "--manifest-path",
            str(ROOT / "tooling" / name / "Cargo.toml"),
            "--release",
            "--locked",
            "--target-dir",
            str(target_dir),
        ],
        cwd=ROOT,
        env=environment,
        check=True,
    )
    target = environment.get("CARGO_BUILD_TARGET")
    output = target_dir / target if target else target_dir
    windows = host_definition(target)["system"] == "Windows" if target else os.name == "nt"
    return output / "release" / (f"{name}.exe" if windows else name)


def install(binary, sysroot):
    commands = sysroot / "libexec/scoop/commands"
    commands.mkdir(parents=True, exist_ok=True)
    shutil.copy2(binary, commands / binary.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("name", choices=["scoop-bundle", "scoop-hmos", "scoop-ios"])
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--target-dir", type=Path)
    args = parser.parse_args()
    if args.name == "scoop-ios" and sys.platform != "darwin":
        parser.error("scoop-ios requires macOS")
    target_dir = args.target_dir or ROOT.parent / "scoop-work" / args.name / "cargo"
    binary = build(args.name, target_dir.resolve())
    install(binary, args.sysroot.resolve())
    print(f"Installed {args.sysroot.resolve() / 'libexec/scoop/commands' / binary.name}")


if __name__ == "__main__":
    main()
