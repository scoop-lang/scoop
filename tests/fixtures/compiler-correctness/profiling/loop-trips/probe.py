import json
import os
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


data = work / "training"
run(*cli, "instrument", source, *native, "--data-dir", data, "--cache-dir", cache)
counts = data / "merged/counts.profdata"
stamp = counts.stat().st_mtime_ns
for mode, flags in (("control", []), ("guided", ["--profile-loop-unroll"])):
    dump = work / mode
    binary = work / (mode + (".exe" if os.name == "nt" else ".out"))
    run(
        *cli,
        "optimize",
        "--data-dir",
        data,
        *flags,
        "--emit",
        "all",
        "--dump-dir",
        dump,
        "-o",
        binary,
    )
    assert counts.stat().st_mtime_ns == stamp
    assert run(binary) == [b"801912"]
    assert run(binary, "reverse") == [b"1603752"]
    report = json.loads(next(dump.rglob("optimizations.json")).read_bytes())
    lir = next(dump.rglob("lir.txt")).read_text()
    trips = {
        row["function"]: (row["entries"], row["backedges"], row["requested_unroll_factor"])
        for row in report.get("loop_trips", [])
    }
    if mode == "control":
        assert not trips and "reference-unroll-hint" not in lir
    else:
        assert trips["sumNodes"] == (24, 6216, 8) and trips["sumTwice"] == (24, 48, 1), trips
        hints = [line for line in lir.splitlines() if "reference-unroll-hint" in line]
        assert len(hints) == 2 and all("@poll.full." in line for line in hints), hints
        assert sorted(line.split()[-1] for line in hints) == ["1", "8"]
