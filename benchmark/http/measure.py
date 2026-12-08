"""Interleave independent wrk processes and record measured-window server CPU."""

import argparse
import itertools
import json
import random
import resource
import shutil
import sqlite3
import statistics
import subprocess
import time
from contextlib import closing
from pathlib import Path

import psutil
from common import (
    CASES,
    ROOT,
    VARIANTS,
    environment,
    integers,
    preflight,
    save,
    snapshot,
    start,
    stop,
)


def load_command(args, case, duration):
    if args.rate is not None:
        command = [
            shutil.which("oha"),
            "-z",
            f"{duration}s",
            "-w",
            "-c",
            str(args.connections),
            "-q",
            str(args.rate),
            "--latency-correction",
            "--http-version",
            "1.1",
            "--worker-threads",
            str(args.client_threads),
            "--no-tui",
            "--output-format",
            "json",
            "-t",
            "5s",
            f"http://127.0.0.1:{args.port}/{case}",
        ]
        if case == "echo":
            command.extend(["-m", "POST", "-d", "x" * 1024, "-T", "application/octet-stream"])
        return command
    return [
        shutil.which("wrk"),
        "-t",
        str(min(args.client_threads, args.connections)),
        "-c",
        str(args.connections),
        "-d",
        f"{duration}s",
        "--timeout",
        "5s",
        "--latency",
        "-s",
        str(ROOT / "load.lua"),
        f"http://127.0.0.1:{args.port}/{case}",
        "--",
        case,
    ]


def load_result(output):
    if output.lstrip().startswith("{"):
        raw = json.loads(output)
        assert not raw["errorDistribution"], raw["errorDistribution"]
        assert set(raw["statusCodeDistribution"]) == {"200"}, raw["statusCodeDistribution"]
        summary = raw["summary"]
        percentiles = raw["latencyPercentiles"]
        result = {
            "requests": raw["statusCodeDistribution"]["200"],
            "duration_us": summary["total"] * 1e6,
            "bytes": summary["totalData"],
            "errors": raw["errorDistribution"],
            "latency_mean_us": summary["average"] * 1e6,
            "p50_us": percentiles["p50"] * 1e6,
            "p90_us": percentiles["p90"] * 1e6,
            "p99_us": percentiles["p99"] * 1e6,
            "first_byte_p99_us": raw["firstBytePercentiles"]["p99"] * 1e6,
            "p999_us": percentiles["p99.9"] * 1e6,
            "max_us": summary["slowest"] * 1e6,
        }
    else:
        line = next(row for row in output.splitlines() if row.startswith("HTTP_BENCH_JSON "))
        result = json.loads(line.removeprefix("HTTP_BENCH_JSON "))
    assert result["requests"] > 0, result
    assert not any(value for key, value in result["errors"].items() if key != "timeout"), result
    result["requests_per_second"] = result["requests"] * 1e6 / result["duration_us"]
    return result


def oha_p80(database, requests):
    with closing(sqlite3.connect(database)) as connection:
        count = connection.execute("SELECT count(*) FROM oha").fetchone()[0]
        if count != requests:
            raise ValueError(f"oha recorded {count} durations for {requests} successful requests")
        # Match oha's other percentiles: sorted element at floor(n * p).
        duration = connection.execute(
            "SELECT duration FROM oha ORDER BY duration LIMIT 1 OFFSET ?", (requests * 4 // 5,)
        ).fetchone()[0]
    return duration * 1e6


def run_sample(args, variant, workers, case, repeat, *, make_load=load_command, verify=preflight):
    directory = args.output / f"{variant}-w{workers}-c{args.connections}-{case}-r{repeat}"
    saved = directory / "result.json"
    if saved.exists():
        result = json.loads(saved.read_text())
        assert result["status"] == "ok", result
        return result
    directory.mkdir()
    server = client = None
    result = {
        "variant": variant,
        "workers": workers,
        "connections": args.connections,
        "case": case,
        "repeat": repeat,
        "tool": getattr(args, "load_tool", "wrk" if args.rate is None else "oha"),
        "rate_per_second": args.rate,
        "cpu_affinity": "none",
        "warmup_s": args.warmup,
        "phase_settle_s": args.phase_settle,
        "requested_s": args.seconds,
        "client_threads": min(args.client_threads, args.connections),
    }
    database = directory / "durations.sqlite" if result["tool"] == "oha" else None
    try:
        server, result["server_command"] = start(args.work, directory, variant, workers, args.port)
        result["verified_before"] = len(verify(args.port))
        warm_command = make_load(args, case, args.warmup)
        warm = subprocess.run(
            warm_command,
            env=environment(),
            text=True,
            capture_output=True,
            timeout=args.warmup + 15,
            check=True,
        )
        (directory / "warmup.stdout").write_text(warm.stdout)
        (directory / "warmup.stderr").write_text(warm.stderr)
        result["warmup"] = load_result(warm.stdout)
        time.sleep(args.phase_settle)
        result["client_command"] = make_load(args, case, args.seconds)
        if database is not None:
            result["client_command"].extend(["--db-url", str(database.resolve())])
        before = snapshot(server.pid)
        children_before = resource.getrusage(resource.RUSAGE_CHILDREN)
        rss = [before["rss_bytes"]]
        threads = [before["threads"]]
        host_cpu = psutil.cpu_times()
        with (
            (directory / "client.stdout").open("w") as output,
            (directory / "client.stderr").open("w") as errors,
        ):
            client = subprocess.Popen(
                result["client_command"], env=environment(), stdout=output, stderr=errors
            )
            deadline = time.monotonic() + args.seconds + 15
            while client.poll() is None:
                if server.poll() is not None:
                    raise RuntimeError("server exited during the load")
                current = snapshot(server.pid)
                rss.append(current["rss_bytes"])
                threads.append(current["threads"])
                if time.monotonic() >= deadline:
                    raise TimeoutError("load generator timeout")
                time.sleep(0.1)
            assert client.returncode == 0, (directory / "client.stderr").read_text()
        after = snapshot(server.pid)
        children_after = resource.getrusage(resource.RUSAGE_CHILDREN)
        host_after = psutil.cpu_times()
        load = load_result((directory / "client.stdout").read_text())
        if database is not None:
            load["p80_us"] = oha_p80(database, load["requests"])
        cpu_s = after["user_s"] - before["user_s"] + after["system_s"] - before["system_s"]
        duration_s = load["duration_us"] / 1e6
        load.update(
            cpu_us_per_request=cpu_s * 1e6 / load["requests"],
            server_cpu_pct=cpu_s * 100 / duration_s,
            user_us_per_request=(after["user_s"] - before["user_s"]) * 1e6 / load["requests"],
            system_us_per_request=(after["system_s"] - before["system_s"]) * 1e6 / load["requests"],
            rss_peak_mib=max(rss + [after["rss_bytes"]]) / 1048576,
            threads_peak=max(threads + [after["threads"]]),
            client_cpu_pct=(
                children_after.ru_utime
                - children_before.ru_utime
                + children_after.ru_stime
                - children_before.ru_stime
            )
            * 100
            / duration_s,
        )
        time.sleep(args.phase_settle)
        result.update(
            status="ok",
            load=load,
            server_before=before,
            server_after=after,
            host_cpu_before=host_cpu._asdict(),
            host_cpu_after=host_after._asdict(),
            verified_after=len(verify(args.port)),
            rss_sample_interval_s=0.1,
        )
        save(saved, result)
        print(
            f"{variant:7} w{workers} c{args.connections:3} {case:9} r{repeat}: "
            f"{load['requests_per_second']:,.0f} req/s, mean {load['latency_mean_us']:,.0f} us, "
            f"p80 {load['p80_us']:,.0f} us, p99 {load['p99_us']:,.0f} us, "
            f"CPU {load['cpu_us_per_request']:.3f} us/req",
            flush=True,
        )
        return result
    except BaseException as error:
        result.update(status="failed", error=repr(error))
        if server is not None:
            result["server_returncode"] = server.poll()
            result["server_stderr"] = (directory / "server.stderr").read_text()
        save(directory / "failure.json", result)
        raise
    finally:
        stop(client)
        stop(server)
        if database is not None:
            database.unlink(missing_ok=True)


def summarize(results):
    groups = {}
    for item in results:
        key = (item["variant"], item["workers"], item["connections"], item["case"])
        groups.setdefault(key, []).append(item["load"])
    summary = []
    metrics = (
        "requests_per_second",
        "latency_mean_us",
        "p50_us",
        "p99_us",
        "cpu_us_per_request",
        "user_us_per_request",
        "system_us_per_request",
        "server_cpu_pct",
        "client_cpu_pct",
        "rss_peak_mib",
        "threads_peak",
    )
    for (variant, workers, connections, case), samples in sorted(groups.items()):
        row = {
            "variant": variant,
            "workers": workers,
            "connections": connections,
            "case": case,
            "samples": len(samples),
        }
        group_metrics = metrics + tuple(
            key for key in ("p80_us", "first_byte_p99_us") if all(key in s for s in samples)
        )
        for metric in group_metrics:
            values = [sample[metric] for sample in samples]
            row[metric] = {
                "median": statistics.median(values),
                "min": min(values),
                "max": max(values),
            }
        summary.append(row)
    return {
        "status": "ok",
        "samples": len(results),
        "requests": sum(item["load"]["requests"] for item in results),
        "verified_responses": sum(
            item["verified_before"] + item["verified_after"] for item in results
        ),
        "errors": sum(sum(item["load"]["errors"].values()) for item in results),
        "groups": summary,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--workers", type=integers, default=[1, 4])
    parser.add_argument("--connections", type=int, default=64)
    parser.add_argument("--case", choices=CASES, action="append")
    parser.add_argument("--variant", choices=VARIANTS, action="append")
    parser.add_argument("--seconds", type=int, default=8)
    parser.add_argument("--warmup", type=int, default=2)
    parser.add_argument("--phase-settle", type=float, default=0.5)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--client-threads", type=int, default=8)
    parser.add_argument(
        "--rate", type=int, help="use oha with a fixed offered request rate and latency correction"
    )
    parser.add_argument("--seed", type=int, default=20261206)
    parser.add_argument("--port", type=int, default=18081)
    args = parser.parse_args()
    if args.rate is not None and args.rate <= 0:
        parser.error("--rate must be positive")
    if args.phase_settle < 0:
        parser.error("--phase-settle must be nonnegative")
    args.work = args.work.resolve()
    args.output.mkdir(parents=True, exist_ok=True)
    randomizer = random.Random(args.seed)
    schedule = []
    for repeat in range(args.repeats):
        configurations = list(itertools.product(args.workers, args.case or CASES))
        randomizer.shuffle(configurations)
        for workers, case in configurations:
            variants = list(args.variant or VARIANTS)
            randomizer.shuffle(variants)
            schedule.extend((variant, workers, case, repeat) for variant in variants)
    save(
        args.output / "schedule.json",
        {
            "arguments": {
                key: str(value) if isinstance(value, Path) else value
                for key, value in vars(args).items()
            },
            "schedule": schedule,
        },
    )
    results = []
    failures = []
    for variant, workers, case, repeat in schedule:
        try:
            results.append(run_sample(args, variant, workers, case, repeat))
        except Exception as error:
            path = (
                args.output
                / f"{variant}-w{workers}-c{args.connections}-{case}-r{repeat}"
                / "failure.json"
            )
            failure = (
                json.loads(path.read_text())
                if path.exists()
                else {
                    "variant": variant,
                    "workers": workers,
                    "connections": args.connections,
                    "case": case,
                    "repeat": repeat,
                    "status": "failed",
                    "error": repr(error),
                }
            )
            failures.append(failure)
            print(
                f"FAILED {variant} w{workers} c{args.connections} {case} r{repeat}: {failure['error']}",
                flush=True,
            )
        summary = summarize(results)
        summary.update(
            status="failed" if failures else ("latency_outliers" if summary["errors"] else "ok"),
            failed_samples=len(failures),
            failures=failures,
        )
        save(args.output / "summary.json", summary)
    print(f"completed {len(results)} valid and {len(failures)} failed samples", flush=True)
    if failures:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
