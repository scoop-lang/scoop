import json
import os
import re
import subprocess
import sys
from pathlib import Path

scoop, pgo, merger, source, directory, cache, sysroot, *native = sys.argv[1:]
work = Path(directory)
cli = [pgo, "--scoop", scoop, "--sysroot", sysroot, "--llvm-profdata", merger]


def run(*args):
    result = subprocess.run(args, cwd=work, capture_output=True, timeout=180)
    assert result.returncode == 0, (args, result.stderr[-3000:])
    return result.stdout.splitlines()


data = work / "data"
run(
    *cli,
    "instrument",
    source,
    *native,
    "--cache-dir",
    cache,
    "--data-dir",
    data,
    "--lockfile",
    work / "cone.lock",
)
observations = json.loads((data / "merged/receivers.json").read_bytes())
[trained] = observations["callables"]
hits = trained["counts"]["bodies"]
assert sorted(hits.values()) == [1, 99] and trained["counts"]["unmapped"] == 0
for name, args in (("control", []), ("guided", ["--profile-callable-targets"])):
    dump = work / name
    exe = work / (name + (".exe" if os.name == "nt" else ".out"))
    run(*cli, "optimize", "--data-dir", data, *args, "--emit", "all", "--dump-dir", dump, "-o", exe)
    for parameters, total, caught in (
        ([], 6105, 1),
        (["reverse"], 3892, 1),
        (["reverse", "third"], 9900, 0),
    ):
        assert [int(n) for n in run(exe, *parameters)] == [total, caught, 100, 100]
    report = json.loads(next(dump.rglob("optimizations.json")).read_bytes())
    rows = report["callable_targets"]
    assert len(rows) == 1 and rows[0]["targets"] == hits
    lir = next(dump.rglob("lir.txt")).read_text()
    if name == "guided":
        assert hits[rows[0]["promoted"]] == 99
        assert report["profile_use"]["consumers"]["callable-target"] == 1
        guard = re.search(r"then @(\S+) else @dispatch\.miss weights=\[99,1\]", lir)
        assert guard, "the promoted target retains its measured guard and fallback"
        hit = lir.split(f"  block {guard[1]}\n")[1].split("  block ")[0]
        assert "local-fn" in hit or "integer_compare_Equal<Int>" in hit
        assert "dispatch[Closure:" not in hit
        assert "dispatch[Closure:" in lir.split("  block dispatch.miss\n")[1].split("  block ")[0]
    else:
        assert rows[0]["promoted"] is None and "  block dispatch.miss\n" not in lir
