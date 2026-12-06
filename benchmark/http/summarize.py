"""Summarize completed HTTP measurements without dropping latency outliers."""

import argparse
import json
import statistics
from collections import defaultdict
from pathlib import Path

from common import CASES, VARIANTS, save
from measure import load_result

SERIES = (
    "primary",
    "json-followup",
    "capacity",
    "large-followup",
    "fixed-rate",
    "concurrency-c1",
    "concurrency-c16",
)
NAMES = {"scoop": "Scoop", "nethttp": "Go net/http", "gin": "Gin", "axum": "Axum"}
LABELS = {
    "plaintext": "文本 13 B",
    "small": "缓存 1 KiB",
    "large": "缓存 64 KiB",
    "json": "JSON 45 B",
    "echo": "回显 1 KiB",
}
METRICS = (
    "requests_per_second",
    "p50_us",
    "p99_us",
    "cpu_us_per_request",
    "server_cpu_pct",
    "client_cpu_pct",
    "rss_peak_mib",
    "threads_peak",
    "user_us_per_request",
    "system_us_per_request",
)


def collect(work):
    samples = []
    recovered = []
    for series in SERIES:
        directory = work / series
        if not directory.exists() and series in ("json-followup", "large-followup"):
            continue
        schedule = json.loads((directory / "schedule.json").read_text())
        count = 0
        for path in sorted(directory.iterdir()):
            if not path.is_dir():
                continue
            if (path / "result.json").exists():
                row = json.loads((path / "result.json").read_text())
            elif (path / "failure.json").exists():
                row = json.loads((path / "failure.json").read_text())
                # Two completed runs were stopped by the original zero-error assertion.
                row["load"] = load_result((path / "client.stdout").read_text())
                row["status"] = "completed_with_latency_outlier"
                recovered.append(
                    {
                        "path": str(path),
                        "errors": row["load"]["errors"],
                        "cpu_available": False,
                        "original_error": row["error"],
                    }
                )
            else:
                continue
            row["path"] = str(path)
            row["series"] = series
            samples.append(row)
            count += 1
        assert count == len(schedule["schedule"]), (series, count, len(schedule["schedule"]))
    groups = defaultdict(list)
    for row in samples:
        key = (
            row["tool"],
            row.get("rate_per_second"),
            row["workers"],
            row["connections"],
            row["case"],
            row["variant"],
        )
        groups[key].append(row["load"])
    summaries = []
    for key, rows in groups.items():
        tool, rate, workers, connections, case, variant = key
        summary = {
            "tool": tool,
            "rate_per_second": rate,
            "workers": workers,
            "connections": connections,
            "case": case,
            "variant": variant,
            "samples": len(rows),
            "latency_outliers": sum(r["errors"].get("timeout", 0) for r in rows),
        }
        for metric in METRICS:
            values = [r[metric] for r in rows if metric in r]
            if values:
                summary[metric] = {
                    "samples": len(values),
                    "median": statistics.median(values),
                    "min": min(values),
                    "max": max(values),
                }
        summaries.append(summary)
    errors = defaultdict(int)
    for row in samples:
        for name, count in row["load"]["errors"].items():
            errors[name] += count
    return {
        "samples": len(samples),
        "measured_requests": sum(row["load"]["requests"] for row in samples),
        "warmup_requests": sum(row["warmup"]["requests"] for row in samples),
        "verified_responses": sum(
            row.get("verified_before", 0) + row.get("verified_after", 0) for row in samples
        ),
        "errors": dict(errors),
        "recovered_completed_runs": recovered,
        "groups": summaries,
        "build": json.loads((work / "build.json").read_text()),
        "verification": json.loads((work / "verification-aligned/summary.json").read_text())[
            "responses"
        ],
    }


def lookup(data, variant, case, workers=4, connections=64, tool="wrk"):
    return next(
        row
        for row in data["groups"]
        if (row["variant"], row["case"], row["workers"], row["connections"], row["tool"])
        == (variant, case, workers, connections, tool)
    )


def median(row, metric):
    return row[metric]["median"]


def figures(data, output):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from matplotlib import font_manager

    font = Path("/System/Library/Fonts/Supplemental/Arial Unicode.ttf")
    if font.exists():
        font_manager.fontManager.addfont(str(font))
        plt.rcParams["font.family"] = font_manager.FontProperties(fname=font).get_name()
    plt.rcParams.update(
        {
            "axes.spines.top": False,
            "axes.spines.right": False,
            "axes.unicode_minus": False,
            "font.size": 10,
        }
    )
    colors = {"scoop": "#2563eb", "nethttp": "#15803d", "gin": "#d97706", "axum": "#7c3aed"}

    def bars(axis, cases, metric, divisor):
        for index, variant in enumerate(VARIANTS):
            rows = [
                lookup(data, variant, case, tool="oha" if metric == "fixed_p99" else "wrk")
                for case in cases
            ]
            key = "p99_us" if metric == "fixed_p99" else metric
            values = [median(row, key) / divisor for row in rows]
            low = [(median(row, key) - row[key]["min"]) / divisor for row in rows]
            high = [(row[key]["max"] - median(row, key)) / divisor for row in rows]
            positions = [i + (index - 1.5) * 0.19 for i in range(len(cases))]
            axis.bar(
                positions,
                values,
                width=0.18,
                label=NAMES[variant],
                color=colors[variant],
                yerr=[low, high],
                capsize=2,
                error_kw={"elinewidth": 0.8},
            )
        axis.set_xticks(range(len(cases)), [LABELS[case] for case in cases])
        axis.grid(axis="y", alpha=0.18)
        axis.set_axisbelow(True)

    fig, axes = plt.subplots(1, 2, figsize=(14, 5.2))
    bars(axes[0], CASES, "requests_per_second", 1000)
    bars(axes[1], CASES, "cpu_us_per_request", 1)
    axes[0].set(ylabel="吞吐（千请求 / 秒）", title="吞吐中位数")
    axes[1].set(ylabel="服务进程 CPU（μs / 请求）", title="每请求 CPU 中位数")
    axes[0].legend(frameon=False, ncols=2)
    fig.suptitle("HTTP/1.1 · 4 worker · 64 连接 · 误差线为独立进程最小 / 最大值")
    fig.tight_layout()
    fig.savefig(output / "overview.png", dpi=180)
    plt.close(fig)

    fig, axes = plt.subplots(1, 2, figsize=(13, 5.2))
    bars(axes[0], ("small", "json"), "fixed_p99", 1000)
    axes[0].set(ylabel="校正后 P99（ms）", title="统一 20,000 请求 / 秒 · 64 连接")
    axes[0].legend(frameon=False, ncols=2)
    for variant in VARIANTS:
        rows = [lookup(data, variant, "small", connections=count) for count in (1, 16, 64, 256)]
        axes[1].errorbar(
            [1, 16, 64, 256],
            [median(row, "requests_per_second") / 1000 for row in rows],
            yerr=[
                [
                    (median(row, "requests_per_second") - row["requests_per_second"]["min"]) / 1000
                    for row in rows
                ],
                [
                    (row["requests_per_second"]["max"] - median(row, "requests_per_second")) / 1000
                    for row in rows
                ],
            ],
            color=colors[variant],
            marker="o",
            capsize=2,
            label=NAMES[variant],
        )
    axes[1].set_xscale("log", base=2)
    axes[1].set_xticks([1, 16, 64, 256], ["1", "16", "64", "256"])
    axes[1].set(xlabel="并发连接", ylabel="吞吐（千请求 / 秒）", title="1 KiB 缓存响应 · 4 worker")
    axes[1].grid(alpha=0.18)
    fig.suptitle("本机回环 · 正常 GC · 三次独立进程 · 阶段间统一等待 0.5 秒")
    fig.tight_layout()
    fig.savefig(output / "latency-concurrency.png", dpi=180)
    plt.close(fig)


def tables(data):
    lines = []
    for workers, connections in ((1, 64), (4, 64), (4, 256)):
        lines.append(f"w{workers} c{connections} throughput / CPU")
        for case in CASES:
            rows = [lookup(data, variant, case, workers, connections) for variant in VARIANTS]
            lines.append(
                LABELS[case]
                + ": "
                + " | ".join(
                    f"{NAMES[row['variant']]} {median(row, 'requests_per_second'):,.0f} / "
                    f"{median(row, 'cpu_us_per_request'):.2f} (n={row['samples']}, "
                    f"cpu n={row['cpu_us_per_request']['samples']})"
                    for row in rows
                )
            )
    lines.append("fixed rate P50 / P99 / range, milliseconds")
    for case in ("small", "json"):
        for variant in VARIANTS:
            row = lookup(data, variant, case, tool="oha")
            lines.append(
                f"{variant} {case}: {median(row, 'p50_us') / 1000:.3f} / "
                f"{median(row, 'p99_us') / 1000:.3f} / "
                f"{row['p99_us']['min'] / 1000:.3f}..{row['p99_us']['max'] / 1000:.3f}"
            )
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--figures", type=Path, required=True)
    args = parser.parse_args()
    data = collect(args.work)
    save(args.work / "combined-summary.json", data)
    (args.work / "tables.txt").write_text(tables(data))
    args.figures.mkdir(parents=True, exist_ok=True)
    figures(data, args.figures)
    print(
        json.dumps(
            {
                key: data[key]
                for key in (
                    "samples",
                    "measured_requests",
                    "errors",
                    "verification",
                    "verified_responses",
                )
            },
            indent=2,
        )
    )
    print(tables(data))


if __name__ == "__main__":
    main()
