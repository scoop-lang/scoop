import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

scoop, pgo, merger, fixture, work, sysroot, *native = sys.argv[1:]
fixture, work = Path(fixture), Path(work)
data, target, cache = work / "data", work / "target", work / "cache"
sources = work / "sources"
shutil.copytree(fixture / "sources", sources)
binary = work / "binary"
artifact = binary / "fixture/hot/1.0.0/cone.slib"
artifact.parent.mkdir(parents=True)
exe = work / ("app.exe" if os.name == "nt" else "app")


def run(*argv, success=True):
    proc = subprocess.run(argv, cwd=work, capture_output=True, timeout=240)
    assert (proc.returncode == 0) == success, (argv, proc.stderr[-4000:])
    return proc


def phase(name, *args, success=True):
    return run(
        pgo,
        "--scoop",
        scoop,
        "--sysroot",
        sysroot,
        "--llvm-profdata",
        merger,
        name,
        "--data-dir",
        data,
        *args,
        success=success,
    )


run(
    scoop,
    "build",
    sources / "hot",
    "--release",
    "--export-ir",
    "full",
    "--sysroot",
    sysroot,
    "--cache-dir",
    cache,
    "--target-dir",
    target,
    "-o",
    artifact,
    *native,
)
train = (
    fixture / "program.scoop",
    "--rebuild-cone",
    "fixture:hot",
    "--cone-path",
    binary,
    "--cone-path",
    sources,
    "--cache-dir",
    cache,
    "--target-dir",
    target,
    *native,
)
phase("instrument", *train)
phase("optimize", "-o", exe)


def report():
    result = json.loads((data / "optimization.json").read_bytes())
    feedback = result["profile_use"]
    source = {row["cone"]: row["summary"] for row in feedback["source_cones"]}
    assert "scoop:scoop.core:0.1.0" in feedback["precompiled_cones"], feedback
    assert "fixture:hot:1.0.0" not in feedback["precompiled_cones"], feedback
    hot = source["fixture:hot:1.0.0"]
    assert hot["consumers"]["branch-weights"] >= 1, hot
    summary = json.loads((data / "merged/summary.json").read_bytes())
    keys = [row["key"] for row in summary["bodies"] if row["name"] == "descend"]
    functions = [row for row in summary["functions"] if row["body"] in keys]
    assert len(functions) == 1 and functions[0]["entry"]["partial"] is False, functions
    assert run(exe).stdout.splitlines() == [b"480"]
    return result["observations"], functions[0]["entry"]["count"]


_, first = report()
assert first > 0
for profile in ("profiling", "release"):
    assert list((target / "pgo-libraries" / profile).rglob("*.slib")), profile
phase("optimize", "-o", exe)
cached, repeated = report()
assert repeated == first and not cached["child_invocations"], cached
phase("instrument")
phase("optimize", "-o", exe)
changed, second = report()
assert second == 2 * first and len(changed["child_invocations"]) == 2, (first, second, changed)
before = exe.read_bytes()
missing = phase("optimize", "--cone-path", binary, "-o", exe, success=False)
assert b"requires matching library source for fixture:hot:1.0.0" in missing.stderr, missing.stderr
assert exe.read_bytes() == before

# A different toolchain recompiles both the application and its selected library.
os.environ["SCOOP_TOOLCHAIN_ID"] = os.environ.get("SCOOP_TOOLCHAIN_ID", "") + "-pgo-rebuild"
phase("optimize", "-o", exe)
rebuilt, count = report()
assert count == second and len(rebuilt["child_invocations"]) == 2, rebuilt
phase("optimize", "-o", exe)
cached, count = report()
assert count == second and not cached["child_invocations"], cached
