"""Build and install a Scoop external command into a development sysroot."""

import argparse
import os
import shutil
import subprocess
from pathlib import Path

from build_support import ROOT
from target_catalog import host_definition

COMMANDS = ("scoop-api", "scoop-pgo")


def build(name, target_dir):
    subprocess.run(
        [
            "cargo",
            "build",
            "-p",
            name,
            "--release",
            "--locked",
            "--target-dir",
            str(target_dir),
        ],
        cwd=ROOT,
        check=True,
    )
    target = os.environ.get("CARGO_BUILD_TARGET")
    output = target_dir / target if target else target_dir
    windows = host_definition(target)["system"] == "Windows" if target else os.name == "nt"
    return output / "release" / (f"{name}.exe" if windows else name)


def install(binary, sysroot):
    commands = sysroot / "libexec/scoop/commands"
    commands.mkdir(parents=True, exist_ok=True)
    return Path(shutil.copy2(binary, commands / binary.name))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("name", choices=COMMANDS)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument("--target-dir", type=Path, default=ROOT / "target")
    args = parser.parse_args()
    binary = build(args.name, args.target_dir.resolve())
    print(f"Installed {install(binary, args.sysroot.resolve())}")


if __name__ == "__main__":
    main()
