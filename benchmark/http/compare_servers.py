"""Interleave fixed old/new Scoop server executables using the existing measurement pipeline."""

import argparse
import itertools
import json
import platform
import random
import shutil
from pathlib import Path

from common import CASES, integers, save
from measure import run_sample, summarize


def http2_load(args, case, duration):
    command = [
        shutil.which("oha"),
        *(["-n", str(duration * args.rate)] if args.rate is not None else ["-z", f"{duration}s"]),
        "-w",
        "-c",
        str(args.connections),
        "-p",
        str(args.http2_parallel),
        "--http-version",
        "2",
        "--worker-threads",
        str(args.client_threads),
        "--no-tui",
        "--output-format",
        "json",
        "-t",
        "5s",
        f"http://127.0.0.1:{args.port}/{case}",
    ]
    if args.rate is not None:
        command += ["-q", str(args.rate), "--latency-correction"]
    if case == "echo":
        command += ["-m", "POST", "-d", "x" * 1024, "-T", "application/octet-stream"]
    return command


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", action="append", required=True, help="LABEL=SERVER")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--protocol", choices=["h1", "h2"], default="h1")
    parser.add_argument("--workers", type=integers, default=[1, 4])
    parser.add_argument("--connections", type=int, default=64)
    parser.add_argument("--http2-parallel", type=int, default=8)
    parser.add_argument("--case", choices=CASES, action="append")
    parser.add_argument("--seconds", type=int, default=8)
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--phase-settle", type=float, default=0.5)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--client-threads", type=int, default=8)
    parser.add_argument("--rate", type=int)
    parser.add_argument("--port", type=int, default=18081)
    args = parser.parse_args()
    if (
        min(
            args.connections,
            args.http2_parallel,
            args.seconds,
            args.warmup,
            args.repeats,
            args.client_threads,
            *args.workers,
        )
        <= 0
    ):
        parser.error("counts and durations must be positive")
    if args.phase_settle < 0 or (args.rate is not None and args.rate <= 0):
        parser.error("phase-settle must be nonnegative and rate must be positive")
    binaries = {}
    for entry in args.binary:
        label, filename = entry.split("=", 1)
        if label in binaries or not label.replace("-", "").isalnum():
            parser.error("binary labels must be unique alphanumeric names")
        binaries[label] = str(Path(filename).resolve(strict=True))
    args.output = args.output.resolve()
    args.output.mkdir(parents=True, exist_ok=False)
    args.work = args.output / "inputs"
    args.work.mkdir()
    save(
        args.work / "build.json",
        {"binaries": binaries, "server_arguments": ["h2"] if args.protocol == "h2" else []},
    )
    randomizer = random.Random(607)
    schedule = []
    for repeat in range(args.repeats):
        jobs = list(itertools.product(binaries, args.workers, args.case or CASES))
        randomizer.shuffle(jobs)
        schedule.extend((*job, repeat) for job in jobs)
    save(
        args.output / "manifest.json",
        {
            "system": platform.platform(),
            "binaries": binaries,
            "protocol": args.protocol,
            "schedule": schedule,
            "arguments": {
                key: str(value) if isinstance(value, Path) else value
                for key, value in vars(args).items()
            },
        },
    )
    options = {}
    if args.protocol == "h2":
        from verify_http2 import preflight_http2

        args.load_tool = "oha"
        options = {"make_load": http2_load, "verify": preflight_http2}
    results = []
    failures = []
    for variant, workers, case, repeat in schedule:
        try:
            results.append(run_sample(args, variant, workers, case, repeat, **options))
        except Exception as error:
            directory = args.output / f"{variant}-w{workers}-c{args.connections}-{case}-r{repeat}"
            failure = json.loads((directory / "failure.json").read_text())
            failures.append(failure)
            print(f"FAILED {variant} {case}: {error}", flush=True)
        summary = summarize(results)
        summary.update(protocol=args.protocol, failed_samples=len(failures), failures=failures)
        save(args.output / "summary.json", summary)
    if failures:
        raise SystemExit("server comparison contains failed samples")


if __name__ == "__main__":
    main()
