#!/usr/bin/env python3
"""Build and measure four local release consumers of the Scoop text libraries."""

import argparse
import json
import shutil
import subprocess
from pathlib import Path

SOURCE = Path(__file__).resolve().parent
DEPENDENCIES = {
    "codec": ("scoop.charset", "scoop.platform"),
    "unicode": ("scoop.text.backend",),
    "words": ("scoop.charset",),
    "readline": ("scoop.charset", "scoop.readline"),
}


def measure(args, kind):
    cone = args.work_dir / "inputs" / kind
    cone.mkdir(parents=True, exist_ok=True)
    for source, destination in (
        (SOURCE / (kind + ".scoop"), cone / "main.scoop"),
        (SOURCE / "measurement.scoop", cone / "measurement.scoop"),
        (SOURCE / "metrics.c", cone / "metrics.c"),
    ):
        shutil.copy2(source, destination)
    dependencies = ("scoop.core", "scoop.std", *DEPENDENCIES[kind])
    (cone / "Cone.toml").write_text(
        'schema = 1\n[cone]\ngroup = "scoop.benchmark"\n'
        f'name = "text-{kind}"\nversion = "0.1.0"\nkind = "executable"\n'
        '[[sources]]\npath = "."\n[dependencies]\n'
        + "".join(f'"scoop:{name}" = "0.1.0"\n' for name in dependencies)
        + '[native]\nc_flags = ["-std=c11", "-Wall", "-Wextra", "-Werror"]\n'
        '[[native.sources]]\npath = "metrics.c"\n'
    )
    executable = args.work_dir / kind
    command = [
        args.scoop,
        "build",
        str(cone),
        "--release",
        "--sysroot",
        str(args.sysroot),
        "--cache-dir",
        str(args.work_dir / "cache"),
        "--target-dir",
        str(args.work_dir / "target" / kind),
        "--lockfile",
        str(args.work_dir / (kind + ".lock")),
        "-o",
        str(executable),
    ]
    if args.linker:
        command += ["--linker", str(args.linker)]
    subprocess.run(command, check=True)
    results = []
    for index in range(args.runs):
        run = subprocess.run([str(executable)], check=True, capture_output=True, text=True)
        (args.work_dir / f"{kind}-{index}.stderr.log").write_text(run.stderr)
        results.append(json.loads(run.stdout))
    result = {"kind": kind, "executable_bytes": executable.stat().st_size, "runs": results}
    (args.work_dir / (kind + ".json")).write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--scoop", default="scoop")
    parser.add_argument("--linker", type=Path)
    parser.add_argument("--kind", choices=DEPENDENCIES)
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    args.work_dir = args.work_dir.resolve()
    args.sysroot = args.sysroot.resolve()
    for kind in (args.kind,) if args.kind else DEPENDENCIES:
        measure(args, kind)


if __name__ == "__main__":
    main()
