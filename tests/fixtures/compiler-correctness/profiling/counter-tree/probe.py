import json
import subprocess
import sys
from pathlib import Path

scoop, pgo, merger, source, directory, cache, sysroot, *native = sys.argv[1:]
work = Path(directory)
cli = [pgo, "--scoop", scoop, "--sysroot", sysroot, "--llvm-profdata", merger]


def run(*args):
    result = subprocess.run(args, cwd=work, capture_output=True, timeout=300)
    assert result.returncode == 0, (args, result.stdout[-800:], result.stderr[-2500:])
    return result.stdout


names = {"main", "chooseTree", "treeThrow", "treeKernel", "delayedFlow", "batchTree", "batchTerm"}
references = {}
slots = {}
for mode, chunk in [("direct", 64), ("local", 64), ("tree", 64), ("tree", 16)]:
    data = work / f"{mode}-{chunk}"
    output = run(
        *cli,
        "instrument",
        source,
        *native,
        "--library-path",
        work,
        "--data-dir",
        data,
        "--cache-dir",
        cache,
        "--opt",
        f"poll={chunk}",
        "--profile-counter-layout",
        mode,
        *(["--emit", "mir", "--dump-dir", work / "dump"] if mode == "tree" else []),
    )
    assert output.splitlines() == [b"12"], output
    summary = json.loads((data / "merged/summary.json").read_bytes())
    bodies = {b["key"]["body"]: b for b in summary["bodies"] if b["name"] in names}
    assert {b["name"] for b in bodies.values()} == names
    if mode == "direct":
        references = bodies
    else:
        for key, body in bodies.items():
            assert body == references[key], (mode, body, references[key])
    records = [
        r
        for path in (data / "builds").rglob("*.profile.json")
        for r in json.loads(path.read_bytes())["records"]
        if r.get("owner") and r["owner"]["body"] in bodies
    ]
    sources = [s for r in records for s in r["sources"]]
    slots[mode] = sum("increment" in s for s in sources)
    if mode == "direct":
        assert slots[mode] == len(sources)
    if mode == "tree":
        assert any("flow" in s for s in sources), sources
        mir = next((work / "dump").rglob("mir.txt")).read_text(encoding="utf-8")
        functions = {f.split()[0]: f for f in mir.split("\n  fun ")[1:]}
        assert f" step {chunk - 1}\n" in functions["batchTree"]
        assert f" step {chunk}\n" in functions["batchTree"]
        assert f" step {chunk}\n" not in functions["treeKernel"]
assert slots["tree"] < slots["local"] < slots["direct"], slots

# Replay one training key and override a different key for the release binary.
dump = work / "policy-dump"
binary = work / "policy-binary"
run(
    *cli,
    "optimize",
    "--data-dir",
    work / "tree-16",
    "--cache-dir",
    cache,
    "--opt",
    "calls=off",
    "--emit",
    "optimizations",
    "--dump-dir",
    dump,
    "-o",
    binary,
)
reports = (json.loads(path.read_bytes()) for path in dump.rglob("optimizations.json"))
report = next(r for r in reports if any(f["name"] == "chooseTree" for f in r["functions"]))
policy = dict(part.split("=") for part in report["optimizer"].split(","))
assert policy["calls"] == "off" and policy["poll"] == "16", policy
assert not report["passes"]["inline"]
assert run(binary).splitlines() == [b"12"]
