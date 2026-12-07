import json
import math
import os
import subprocess
import sys
from pathlib import Path

scoop, pgo, merger, source, directory, cache, sysroot, *native = sys.argv[1:]
work = Path(directory)
cli = [pgo, "--scoop", scoop, "--sysroot", sysroot, "--llvm-profdata", merger]


def run(*args):
    result = subprocess.run(args, cwd=work, capture_output=True, timeout=600)
    assert result.returncode == 0, (args, result.stderr[-3000:])
    return result.stdout


data = work / "training with % and spaces"
run(
    *cli,
    "instrument",
    source,
    *native,
    "--rebuild-cone",
    "scoop:scoop.core",
    "--data-dir",
    data,
    "--cache-dir",
    cache,
)
counts = data / "merged/counts.profdata"
stamp = counts.stat().st_mtime_ns
index = data / "merged/profile.json"
comparison = json.loads(run(*cli, "compare", index, index))["copy_lengths"]
sites = [row for row in comparison["sites"] if row["baseline_count"] == "100"]
assert len(sites) == 2 and all(math.isclose(s["overlap"], 0.99) for s in sites), sites
expected = {"sizes": {"16": 99}, "other": 1, "partial": False}
for mode, flags in (("control", []), ("guided", ["--profile-copy-lengths"])):
    dump = work / mode
    binary = work / (mode + (".exe" if os.name == "nt" else ".out"))
    run(
        *cli,
        "optimize",
        "--data-dir",
        data,
        *flags,
        "--emit",
        "optimizations",
        "--dump-scope",
        "sources",
        "--dump-dir",
        dump,
        "-o",
        binary,
    )
    assert counts.stat().st_mtime_ns == stamp
    assert run(binary).splitlines() == [b"4253693"]
    assert run(binary, "long").splitlines() == [b"2487171"]
    measured = [
        row
        for path in dump.rglob("optimizations.json")
        for row in json.loads(path.read_bytes()).get("copy_lengths", [])
        if row["distribution"] == expected
    ]
    sites = {json.dumps(row["site"], sort_keys=True) for row in measured}
    assert len(sites) == 2, measured
    guards = [row["guard"] for row in measured if row["guard"] is not None]
    assert guards == ([[16, [99, 1]]] * 2 if flags else []), guards
assert not (work / "default.profraw").exists()
