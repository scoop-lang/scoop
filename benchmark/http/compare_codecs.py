"""Compare fixed HTTP codec executables using identical public-API workloads."""

import argparse
import hashlib
import json
import os
import platform
import random
import statistics
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "tests/benchmarks"))
from process_metrics import gc_statistics, run_process  # noqa: E402

COUNTS = {
    "h1-headers": 200000,
    "h1-bytewise": 20000,
    "h1-chunked": 100000,
    "h1-body": 20000,
    "h2-headers": 50000,
    "h2-bytewise": 10000,
    "h2-body": 10000,
    "h2-multiplex": 50016,
    "h2-unique": 50000,
}
CHECKS = {
    "h1-headers": 6,
    "h1-bytewise": 6,
    "h1-chunked": 11,
    "h1-body": 65542,
    "h2-headers": 202,
    "h2-bytewise": 202,
    "h2-body": 16586,
    "h2-multiplex": 202,
    "h2-unique": 202,
}


def save(path, data):
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", action="append", required=True, help="LABEL=EXECUTABLE")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--case", choices=COUNTS, action="append")
    parser.add_argument("--repeats", type=int, default=5)
    parser.add_argument("--scale", type=float, default=1.0)
    parser.add_argument("--gc-stats", action="store_true")
    args = parser.parse_args()
    if args.repeats <= 0 or args.scale <= 0:
        parser.error("repeats and scale must be positive")
    binaries = {}
    for entry in args.binary:
        label, path = entry.split("=", 1)
        if label in binaries or not label.replace("-", "").isalnum():
            parser.error("binary labels must be unique alphanumeric names")
        binaries[label] = str(Path(path).resolve(strict=True))
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    environment = {
        key: value
        for key, value in os.environ.items()
        if not key.startswith("SCOOP_GC_")
        and key not in {"SCOOP_RECEIVER_PROFILE", "LD_PRELOAD", "DYLD_INSERT_LIBRARIES"}
    }
    if args.gc_stats:
        environment["SCOOP_GC_STATS"] = "1"
    manifest = {
        "system": platform.platform(),
        "machine": platform.machine(),
        "processor": platform.processor(),
        "binaries": binaries,
        "source_sha256": hashlib.sha256(
            (REPO / "benchmark/http/codecs.scoop").read_bytes()
        ).hexdigest(),
        "repeats": args.repeats,
        "scale": args.scale,
        "gc_statistics": args.gc_stats,
        "counts": COUNTS,
        "warmup_requests": 1000,
        "timing": "kernel wall and process CPU exclude warmup; RSS covers the whole process",
    }
    save(output / "manifest.json", manifest)
    randomizer = random.Random(607)
    samples = []
    for repeat in range(args.repeats):
        jobs = [(case, label) for case in args.case or COUNTS for label in binaries]
        randomizer.shuffle(jobs)
        for case, label in jobs:
            count = max(1, round(COUNTS[case] * args.scale))
            directory = output / f"{repeat}-{case}-{label}"
            directory.mkdir()
            command = [binaries[label], case, str(count)]
            print(f"{repeat + 1}/{args.repeats} {case} {label}", flush=True)
            sample = {"repeat": repeat, "case": case, "variant": label, "command": command}
            try:
                process = run_process(
                    command, environment, directory / "stdout", directory / "stderr"
                )
                kind, requests, wall, cpu, checksum, warm = (
                    (directory / "stdout").read_text().split()
                )
                if (
                    kind != case
                    or int(requests) != count
                    or int(checksum) != count * CHECKS[case]
                    or int(warm) != 1000 * CHECKS[case]
                ):
                    raise ValueError("codec benchmark checksum or count mismatch")
                sample.update(
                    {
                        "requests": count,
                        "wall_ns_per_request": int(wall) / count,
                        "cpu_ns_per_request": int(cpu) / count,
                        "checksum": int(checksum),
                        **process,
                    }
                )
                if args.gc_stats:
                    sample["gc"] = gc_statistics((directory / "stderr").read_text(), label)
            except Exception as error:
                sample["error"] = str(error)
                print(f"FAILED: {error}", flush=True)
            save(directory / "result.json", sample)
            samples.append(sample)
            save(output / "samples.json", samples)
    summary = []
    for case in args.case or COUNTS:
        for label in binaries:
            records = [s for s in samples if s["case"] == case and s["variant"] == label]
            valid = [s for s in records if "error" not in s]
            row = {
                "case": case,
                "variant": label,
                "valid": len(valid),
                "failed": len(records) - len(valid),
            }
            for metric in ("wall_ns_per_request", "cpu_ns_per_request", "peak_rss_bytes"):
                values = [s[metric] for s in valid]
                if values:
                    row[metric] = {
                        "median": statistics.median(values),
                        "min": min(values),
                        "max": max(values),
                    }
            summary.append(row)
    save(output / "summary.json", summary)
    if any("error" in sample for sample in samples):
        raise SystemExit("benchmark contains failed samples; see samples.json")


if __name__ == "__main__":
    main()
