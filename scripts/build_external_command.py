"""Build and install a Scoop external command into a development sysroot."""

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
    crate = ROOT / ("compiler/api" if name == "scoop-api" else f"tooling/{name}")
    subprocess.run(
        [
            "cargo",
            "build",
            "--manifest-path",
            str(crate / "Cargo.toml"),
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
    return Path(shutil.copy2(binary, commands / binary.name))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "name", choices=["scoop-api", "scoop-bundle", "scoop-hmos", "scoop-ios", "scoop-pgo"]
    )
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--target-dir", type=Path)
    args = parser.parse_args()
    if args.name == "scoop-ios" and sys.platform != "darwin":
        parser.error("scoop-ios requires macOS")
    default_target = (
        ROOT / "target"
        if args.name in ("scoop-api", "scoop-pgo")
        else ROOT.parent / "scoop-work" / args.name / "cargo"
    )
    target_dir = args.target_dir or default_target
    binary = build(args.name, target_dir.resolve())
    print(f"Installed {install(binary, args.sysroot.resolve())}")


if __name__ == "__main__":
    main()
