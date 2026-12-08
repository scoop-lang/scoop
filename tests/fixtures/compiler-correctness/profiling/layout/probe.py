import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

scoop, pgo, merger, source, work, sysroot, *native = sys.argv[1:]
work = Path(work)
data = work / "data"


def run(*argv):
    result = subprocess.run(argv, capture_output=True, cwd=work, timeout=180)
    assert result.returncode == 0, (argv, result.stdout[-1000:], result.stderr[-4000:])
    return result.stdout


def phase(phase, *args):
    return run(
        pgo,
        "--scoop",
        scoop,
        "--sysroot",
        sysroot,
        "--llvm-profdata",
        merger,
        phase,
        "--data-dir",
        data,
        *args,
    )


def addresses(mapfile):
    contents = mapfile.read_text().split("# Symbols:\n", 1)[1]
    live = contents.partition("# Dead Stripped Symbols:")[0]
    symbols = {}
    for line in live.splitlines():
        if line.startswith("0x"):
            address, _, record = line.split("\t", 2)
            name = record.split("] ", 1)[1]
            if name.startswith("_scoop$1$cb$"):
                symbols[name] = int(address, 16)
    return symbols


# ld64.lld's map preserves final addresses of local symbols even when the
# release executable is stripped. The same linker and object inputs serve both links.
if "--linker" in native:
    real = Path(native.pop(native.index("--linker") + 1))
    native.remove("--linker")
else:
    candidates = [Path(sysroot) / "libexec/llvm/bin/lld"]
    if prefix := os.environ.get("LLVM_SYS_221_PREFIX"):
        candidates.append(Path(prefix) / "bin/lld")
    if command := shutil.which("lld"):
        candidates.append(Path(command))
    real = next(path for path in candidates if path.is_file())
scratch = tempfile.TemporaryDirectory(dir=work)
wrapper = Path(scratch.name) / "lld"
mapfile = work / "linked.map"
wrapper.write_text(
    "#!/bin/sh\n"
    'for arg in "$@"; do\n'
    f'  if [ "$arg" = "-o" ]; then exec {shlex.quote(str(real))} "$@" -map {shlex.quote(str(mapfile))}; fi\n'
    "done\n"
    f'exec {shlex.quote(str(real))} "$@"\n'
)
wrapper.chmod(0o755)
native += ["--linker", str(wrapper)]
phase("instrument", source, "--cache-dir", Path(scratch.name) / "cache", *native)
ordinary, ordered = work / "feedback", work / "ordered"
phase("optimize", "-o", ordinary)
before = addresses(mapfile.rename(work / "baseline.map"))
baseline = json.loads((data / "optimization.json").read_bytes())
phase("optimize", "--profile-function-layout", "-o", ordered)
after = addresses(mapfile)
layout = json.loads((data / "optimization.json").read_bytes())


def compile_keys(build):
    return {node["identity"]: node["cache_key"] for node in build["observations"]["nodes"]}


assert compile_keys(baseline) == compile_keys(layout)
assert layout["observations"]["child_invocations"] == [], layout["observations"]
assert run(ordinary) == run(ordered) == b"12549\n"

summary = json.loads((data / "merged/summary.json").read_bytes())
keys = {row["name"]: row["key"] for row in summary["bodies"]}


def symbol(name):
    return next(row["symbol"] for row in summary["functions"] if row["body"] == keys[name])


left, right, dead = (symbol(name) for name in ("hotLeft", "hotRight", "unusedBody"))
calls = [
    edge for cone in layout["profile_use"]["source_cones"] for edge in cone["summary"]["hot_calls"]
]
assert any(
    {edge["caller"], edge["callee"]} == {left, right} and edge["count"] == 4096 for edge in calls
), calls
left, right, dead = ("_" + name for name in (left, right, dead))
assert dead not in before and dead not in after
lo, hi = sorted((after[left], after[right]))
assert not any(lo < address < hi for address in after.values()), (lo, hi)
assert hi - lo <= abs(before[left] - before[right]), (before[left], before[right], lo, hi)

scratch.cleanup()
