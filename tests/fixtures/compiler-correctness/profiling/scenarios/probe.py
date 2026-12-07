import json
import math
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

scoop, pgo, merger, project, directory, cache, sysroot, *native = sys.argv[1:]
work = Path(directory)
data = work / "training"
exe = work / ("app.exe" if os.name == "nt" else "app")
cli = [pgo, "--scoop", scoop, "--sysroot", sysroot, "--llvm-profdata", merger]


def run(command, success=True):
    result = subprocess.run(command, cwd=work, capture_output=True, timeout=180)
    assert (result.returncode == 0) == success, (command, result.stderr[-4000:])
    return result


def train(mode, collection=data):
    return run(
        [
            *cli,
            "instrument",
            project,
            *native,
            "--cache-dir",
            cache,
            "--lockfile",
            work / "app.lock",
            "--target-dir",
            work / "target",
            "--data-dir",
            collection,
            "--",
            mode,
        ]
    )


def optimize(*args, success=True):
    return run([*cli, "optimize", "--data-dir", data, "-o", exe, *args], success=success)


def merged(filename):
    return json.loads((data / "merged" / filename).read_bytes())


def types():
    (site,) = merged("receivers.json")["sites"]
    return sorted(site["types"].values())


def edges():
    main = next(body for body in merged("summary.json")["bodies"] if body["name"] == "main")
    return {
        pos["position"]: pos["count"]
        for pos in main["positions"]
        if pos["kind"] in ("then-edge", "else-edge") and pos["count"] is not None
    }


assert train("interactive").stdout.splitlines() == [b"5060"]
(first,) = list((data / "runs").iterdir())
assert types() == [10, 90]
original = edges()
hot = [key for key, value in original.items() if value == 90]
cold = [key for key, value in original.items() if value == 10]
assert hot and cold, original
shutil.copytree(data / "merged", data / "interactive")
assert train("batch").stdout.splitlines() == [b"5140"]
assert types() == [100, 100]
assert all(edges()[key] == 100 for key in hot + cold)
weight = ("--run-weight", first.name + "=3")
optimize(*weight, "--emit", "mir", "--dump-dir", work / "ir")
assert types() == [120, 280]
weighted = edges()
assert all(weighted[key] == 280 for key in hot) and all(weighted[key] == 120 for key in cold)
mir = "\n".join(p.read_text() for p in (work / "ir").rglob("mir.txt"))
assert re.search(
    r"branch bb\d+ bb\d+ weights=\[280,120\]\n\s+Type Boolean\n\s+ExactReceiver First", mir
), mir[-3000:]
assert run([exe, "interactive"]).stdout.splitlines() == [b"5060"]
assert run([exe, "batch"]).stdout.splitlines() == [b"5140"]
counts = data / "merged/counts.profdata"
stamp = counts.stat().st_mtime_ns
optimize(*weight)
assert counts.stat().st_mtime_ns == stamp
assert not json.loads((data / "optimization.json").read_bytes())["observations"][
    "child_invocations"
]
before = exe.read_bytes()
for invalid in ("unknown=3", first.name + "=0", first.name + "=18446744073709551615"):
    result = optimize("--run-weight", invalid, success=False)
    assert b"run" in result.stderr or b"overflow" in result.stderr, result.stderr
    assert counts.stat().st_mtime_ns == stamp and exe.read_bytes() == before
assert b"duplicate" in optimize(*weight, *weight, success=False).stderr
optimize()
assert types() == [100, 100]


batch = work / "batch"
assert train("batch", batch).stdout.splitlines() == [b"5140"]
interactive_index = data / "interactive/profile.json"


def compare(left, right):
    return json.loads(run([*cli, "compare", left, right]).stdout)


different = compare(interactive_index, batch / "merged/profile.json")
assert math.isclose(different["receivers"]["overlap"], 0.2), different["receivers"]
assert math.isclose(different["receivers"]["sites"][0]["overlap"], 0.2)
assert any(
    row["site"]["name"] == "main" and math.isclose(row["overlap"] or 0, 0.2)
    for row in different["branches"]["sites"]
)
same = compare(interactive_index, interactive_index)
assert all(
    math.isclose(same[group]["overlap"], 1.0) for group in ("entries", "branches", "receivers")
)
assert same["entries"]["baseline"]["measured_zero"] > 0
