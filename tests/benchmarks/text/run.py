#!/usr/bin/env python3
"""Build and compare local release consumers of the Scoop text libraries."""

import argparse
import json
import shutil
import statistics
import subprocess
from pathlib import Path

SOURCE = Path(__file__).resolve().parent
DEPENDENCIES = {
    "codec": ("scoop.charset", "scoop.platform"),
    "unicode": ("scoop.charset",),
    "words": ("scoop.charset",),
    "width": ("scoop.charset",),
    "idna": ("scoop.idna",),
    "punycode": ("scoop.idna",),
    "readline": ("scoop.charset", "scoop.readline"),
}


def build(args, kind, variant, scoop, sysroot):
    cone = args.work_dir / "inputs" / variant / kind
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
    executable = args.work_dir / "bin" / variant / kind
    executable.parent.mkdir(parents=True, exist_ok=True)
    command = [
        scoop,
        "build",
        str(cone),
        "--release",
        "--sysroot",
        str(sysroot),
        "--cache-dir",
        str(args.work_dir / "cache"),
        "--target-dir",
        str(args.work_dir / "target" / variant / kind),
        "--lockfile",
        str(args.work_dir / (variant + "-" + kind + ".lock")),
        "-o",
        str(executable),
    ]
    if args.linker:
        command += ["--linker", str(args.linker)]
    subprocess.run(command, check=True)
    return executable


def measure(args, kind):
    variants = [("current", args.scoop, args.sysroot)]
    if args.reference_sysroot:
        variants.insert(
            0,
            ("reference", args.reference_scoop or args.scoop, args.reference_sysroot),
        )
    executables = {
        variant: build(args, kind, variant, scoop, sysroot) for variant, scoop, sysroot in variants
    }
    results = {variant: [] for variant in executables}
    for index in range(args.runs):
        order = list(executables)
        if index % 2:
            order.reverse()
        for variant in order:
            run = subprocess.run(
                [str(executables[variant])], check=True, capture_output=True, text=True
            )
            (args.work_dir / f"{variant}-{kind}-{index}.stderr.log").write_text(run.stderr)
            results[variant].append(json.loads(run.stdout))
    checksums = {row["checksum"] for rows in results.values() for row in rows}
    if len(checksums) != 1:
        raise ValueError(f"{kind}: consumer checksums differ")
    result = {
        "kind": kind,
        "variants": {
            variant: {
                "executable_bytes": executables[variant].stat().st_size,
                "median_ns": statistics.median(row["elapsed_ns"] for row in rows),
                "runs": rows,
            }
            for variant, rows in results.items()
        },
    }
    (args.work_dir / (kind + ".json")).write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, required=True)
    parser.add_argument("--scoop", default="scoop")
    parser.add_argument("--reference-sysroot", type=Path)
    parser.add_argument("--reference-scoop")
    parser.add_argument("--linker", type=Path)
    parser.add_argument("--kind", choices=DEPENDENCIES)
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if args.reference_scoop and not args.reference_sysroot:
        parser.error("--reference-scoop requires --reference-sysroot")
    args.work_dir = args.work_dir.resolve()
    args.sysroot = args.sysroot.resolve()
    if args.reference_sysroot:
        args.reference_sysroot = args.reference_sysroot.resolve()
    for kind in (args.kind,) if args.kind else DEPENDENCIES:
        measure(args, kind)


if __name__ == "__main__":
    main()
