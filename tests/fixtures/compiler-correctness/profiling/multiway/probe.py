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


for name, params, hot, cold in (("first", [], 8, 3), ("reverse", ["reverse"], 3, 8)):
    data = work / name
    run(
        *cli, "instrument", source, *native, "--data-dir", data, "--cache-dir", cache, "--", *params
    )
    dump = data / "dump"
    exe = data / ("app.exe" if os.name == "nt" else "app")
    counts = data / "merged/counts.profdata"
    stamp = counts.stat().st_mtime_ns
    if name == "first":
        run(*cli, "optimize", "--data-dir", data, "-o", exe)
        controls = json.loads((data / "optimization.json").read_bytes())
        assert all(
            "switch-weights" not in cone["summary"]["consumers"]
            for cone in controls["profile_use"]["source_cones"]
        )
    run(
        *cli,
        "optimize",
        "--profile-switch-weights",
        "--data-dir",
        data,
        "--emit",
        "all",
        "--dump-dir",
        dump,
        "-o",
        exe,
    )
    assert counts.stat().st_mtime_ns == stamp
    assert run(exe) == [b"758"] and run(exe, "reverse") == [b"1090"]
    report = json.loads(next(dump.rglob("optimizations.json")).read_bytes())
    assert report["profile_use"]["consumers"]["switch-weights"] >= 1, report["profile_use"]
    expected = {None: 3, hot: 90, cold: 7, 29: 0}
    for switch in report["switches"]:
        cases = [row["case"] for row in switch["edges"]]
        counts = {row["case"]: row["count"]["count"] for row in switch["edges"]}
        if counts == expected:
            assert cases[0] is None and switch["weights"] == [max(1, expected[k]) for k in cases]
            break
    else:
        raise AssertionError(report["switches"])
