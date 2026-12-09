#!/usr/bin/env python3
"""Measure macOS Gallery redraw, hover or scroll work against a prepared sysroot."""

import argparse
import json
import os
import re
import statistics
import subprocess
import sys
from pathlib import Path


def observation(executable, environment, log, workload):
    command = [str(executable)]
    if workload != "hover":
        command.append(workload)
    result = subprocess.run(command, capture_output=True, text=True, env=environment, timeout=90)
    log.write_text(result.stdout + result.stderr)
    if result.returncode:
        raise RuntimeError(f"Gallery exited with {result.returncode}; inspect {log}")
    if workload != "hover" and f"workload={workload}" not in result.stdout.splitlines():
        raise RuntimeError(f"probe did not run {workload}; inspect {log}")
    motion = re.search(r"motion_frames=(\d+)", result.stdout)
    idle = re.search(r"idle_frames=(\d+)", result.stdout)
    counters = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    if not motion or not idle or len(counters) != 2:
        raise RuntimeError(f"incomplete Gallery observation; inspect {log}")
    frames = int(motion.group(1))
    if (
        frames == 0
        or not counters[0]["buffers"]
        or counters[0]["completed"] != counters[0]["buffers"]
    ):
        raise RuntimeError(f"motion work has not completed; inspect {log}")
    if workload == "redraw" and frames != 120:
        raise RuntimeError(f"expected 120 presented frames; inspect {log}")
    sample = {
        "frames": frames,
        "passes_per_frame": counters[0]["passes"] / frames,
        "target_pixels_per_frame": counters[0]["target_pixels"] / frames,
        "gpu_ms_per_frame": counters[0]["gpu_ms"] / frames,
        "idle_frames": int(idle.group(1)),
        "idle_buffers": counters[1]["buffers"],
    }
    if "allocated_bytes" in counters[0]:
        sample.update(
            cpu_ms_per_frame=counters[0]["cpu_ms"] / frames,
            allocated_bytes_per_frame=counters[0]["allocated_bytes"] / frames,
            minor_gc=counters[0]["minor_gc"],
            full_gc=counters[0]["full_gc"],
        )
    return sample


def summarize(samples):
    return {
        "samples": samples,
        "median": {
            key: statistics.median(sample[key] for sample in samples)
            for key in (
                "passes_per_frame",
                "target_pixels_per_frame",
                "gpu_ms_per_frame",
                "cpu_ms_per_frame",
                "allocated_bytes_per_frame",
            )
            if key in samples[0]
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--scoop", type=Path)
    parser.add_argument("--sysroot", type=Path)
    parser.add_argument("--cache-dir", type=Path)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--workload", choices=("hover", "scroll", "redraw"), default="hover")
    parser.add_argument("--trace-passes", action="store_true")
    parser.add_argument(
        "--baseline", type=Path, help="alternate runs with a previously built probe"
    )
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("this observation uses macOS Metal command buffers")
    if args.runs < 1:
        parser.error("--runs must be positive")
    if args.baseline and not args.baseline.is_file():
        parser.error("--baseline must name a previously built probe")
    root = Path(__file__).resolve().parents[2]
    work = args.work_dir.resolve()
    work.mkdir(parents=True, exist_ok=True)
    cone = work / "hover"
    cone.mkdir(exist_ok=True)
    source = cone / "src"
    if not source.exists():
        source.symlink_to(root / "sysroot/libraries/ui/src/scoop.ui.component/examples/shadcn/src")
    assets = Path(__file__).parent / "hover"
    for name in ("probe.scoop", "profile.m"):
        content = (assets / name).read_bytes()
        destination = cone / name
        if not destination.exists() or destination.read_bytes() != content:
            destination.write_bytes(content)
    manifest = (
        (assets / "Cone.template.toml")
        .read_text()
        .replace(
            "@SURFACE_TEST_NATIVE@",
            str(root / "sysroot/libraries/ui/src/scoop.surface/test-native"),
        )
    )
    destination = cone / "Cone.toml"
    if not destination.exists() or destination.read_text() != manifest:
        destination.write_text(manifest)
    executable = work / "hover-profile"
    command = [
        str((args.scoop or root / "target/release/scoop").absolute()),
        "build",
        str(cone),
        "--release",
        "--sysroot",
        str((args.sysroot or root / "sysroot").resolve()),
        "--cache-dir",
        str((args.cache_dir or root / "tmp/sysroot/aarch64-apple-darwin/cache").resolve()),
        "--target-dir",
        str(work / "target"),
        "-o",
        str(executable),
    ]
    with (work / "build.log").open("w") as log:
        subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, check=True)
    environment = os.environ.copy()
    if args.trace_passes:
        environment["SCOOP_UI_GPU_TRACE"] = "1"
    samples = []
    baseline = []
    for run in range(args.runs):
        programs = [("after", executable, samples)]
        if args.baseline:
            programs.insert(0, ("before", args.baseline.resolve(), baseline))
            if run % 2:
                programs.reverse()
        for name, program, destination in programs:
            sample = observation(
                program, environment, work / f"{name}-{run + 1}.log", args.workload
            )
            destination.append(sample)
            print(json.dumps({"stage": name, **sample}), flush=True)
    report = summarize(samples)
    report["workload"] = args.workload
    if baseline:
        report["baseline"] = summarize(baseline)
        report["ratio_after_before"] = {
            key: value / report["baseline"]["median"][key]
            for key, value in report["median"].items()
            if report["baseline"]["median"].get(key, 0) > 0
        }
        paired = {}
        for key in report["median"]:
            changes = [
                100 * (samples[index][key] / before[key] - 1)
                for index, before in enumerate(baseline)
                if before.get(key, 0) > 0
            ]
            if changes:
                paired[key] = statistics.median(changes)
        report["median_paired_change_pct"] = paired
    (work / "summary.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({"median": report["median"]}), flush=True)


if __name__ == "__main__":
    main()
