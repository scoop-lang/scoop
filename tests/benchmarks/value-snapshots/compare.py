"""Build the same two-Cone workload or compare two native executables."""

import argparse
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import time
import tomllib
from pathlib import Path

SOURCE = Path(__file__).resolve().parent


def build(args):
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    for cone in ("provider", "consumer"):
        shutil.copytree(SOURCE / cone, work / cone, dirs_exist_ok=True)
    (work / "artifacts").mkdir(exist_ok=True)
    native_flags = []
    if args.target.endswith("apple-darwin"):
        minimum = os.environ.get("MACOSX_DEPLOYMENT_TARGET")
        if not minimum:
            with (SOURCE.parents[2] / "scripts/release.toml").open("rb") as config:
                minimum = tomllib.load(config)["targets"][args.target]["minimum_os"]
        native_flags.append(f"-mmacosx-version-min={minimum}")
    subprocess.run(
        [
            args.cc,
            *native_flags,
            "-O2",
            "-fPIC",
            "-c",
            SOURCE / "native.c",
            "-o",
            work / "native.o",
        ],
        check=True,
    )
    subprocess.run(["ar", "rcs", work / "libvalue_bench.a", work / "native.o"], check=True)
    tools = args.tools.resolve()
    common = [
        tools / "scoop",
        "build",
        "--release",
        "--target",
        args.target,
        "--sysroot",
        args.sysroot.resolve(),
        "--scoopc",
        tools / "scoopc",
        "--cc",
        args.cc,
        "--library-path",
        work,
        "--cache-dir",
        work / "cache",
        "--target-dir",
        work / "target",
        "--emit",
        "all",
        "--dump-dir",
        work / "dump",
    ]
    if args.unwind_prefix:
        common.extend(["--unwind-prefix", args.unwind_prefix.resolve()])
    for cone, output in [
        ("provider", work / "artifacts/provider.slib"),
        ("consumer", work / "bench"),
    ]:
        subprocess.run([*common, work / cone, "-o", output], check=True)


def text_size(binary):
    darwin = platform.system() == "Darwin"
    listing = subprocess.check_output(["size", "-m" if darwin else "-A", binary], text=True)
    pattern = r"Section __text:\s+(\d+)" if darwin else r"^\.text\s+(\d+)"
    return int(re.search(pattern, listing, re.M)[1])


def timed(binary, case):
    start = time.perf_counter_ns()
    output = subprocess.check_output([binary, case], text=True)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    n = 80_000_002
    count = n // 8
    expected = {
        "abi": n + 3,
        "slots": n + 5,
        "borrow": count * (count - 1) + 39 * count + 2 * (count // 2),
        "fields": n * (n - 1) // 2 + 15 * n,
        "address": n * (n - 1) // 2 + 5 * ((n + 4095) // 4096),
        "closure": count * (count - 1) // 2 + 5 * count,
    }[case]
    if output.strip() != str(expected):
        raise ValueError(f"{case} returned {output.strip()}, expected {expected}")
    return elapsed


def measure(args):
    bins = [args.before.resolve(), args.after.resolve()]
    samples = [[], []]
    for b in bins:
        timed(b, args.case)
    for i in range(args.runs):
        for idx in (0, 1) if i % 2 == 0 else (1, 0):
            samples[idx].append(timed(bins[idx], args.case))

    def report(binary, values):
        quartiles = statistics.quantiles(values, n=4, method="inclusive")
        return {
            "milliseconds": values,
            "median": statistics.median(values),
            "iqr": quartiles[2] - quartiles[0],
            "text_bytes": text_size(binary),
        }

    print(
        json.dumps(
            {
                "case": args.case,
                "machine": platform.machine(),
                "host": platform.node(),
                "before": report(bins[0], samples[0]),
                "after": report(bins[1], samples[1]),
            }
        )
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    compiler = commands.add_parser("build")
    for key in ["work", "tools", "sysroot"]:
        compiler.add_argument("--" + key, type=Path, required=True)
    compiler.add_argument("--target", required=True)
    compiler.add_argument("--cc", required=True)
    compiler.add_argument("--unwind-prefix", type=Path)
    timing = commands.add_parser("measure")
    timing.add_argument("--before", type=Path, required=True)
    timing.add_argument("--after", type=Path, required=True)
    timing.add_argument(
        "--case", choices=["abi", "slots", "borrow", "fields", "address", "closure"], required=True
    )
    timing.add_argument("--runs", type=int, default=11)
    args = parser.parse_args()
    if args.command == "build":
        build(args)
    else:
        measure(args)
