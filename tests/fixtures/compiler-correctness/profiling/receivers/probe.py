import json
import os
import subprocess
import sys
import tomllib
from pathlib import Path

scoop, pgo, merger, project, directory, cache, sysroot, *native = sys.argv[1:]
work = Path(directory)
data = work / "receiver data"
suffix = ".exe" if os.name == "nt" else ""
train = work / ("train" + suffix)
optimized = work / ("optimized" + suffix)
cli = [pgo, "--scoop", scoop, "--sysroot", sysroot, "--llvm-profdata", merger, "--enable-gc-stress"]


def run(command, output=b"", expected=0, **env):
    result = subprocess.run(
        list(map(str, command)),
        cwd=work,
        env={**os.environ, **env},
        capture_output=True,
        timeout=180,
    )
    assert result.returncode == expected and result.stdout == output, result
    return result.stderr


def read(name):
    return json.loads((data / name).read_bytes())


run(
    [
        *cli,
        "instrument",
        project,
        *native,
        "--cache-dir",
        cache,
        "--lockfile",
        work / "receiver.lock",
        "--data-dir",
        data,
        "-o",
        train,
        "--",
        "train",
    ],
    b"ok\n",
)
index = read("merged/profile.json")
assert index["receivers"] == "receivers.json"
single = read("merged/receivers.json")
sites = [s for s in single["sites"] if sorted(s["types"].values()) == [1, 99]]
assert len(sites) == 1, single
before = set((data / "runs").iterdir())
info = run([*cli, "instrument", "--no-run", "--data-dir", data, "-o", train, "--", "train"])
assert b"SCOOP_PGO_RECEIVERS=1" in info, info
(pending,) = set((data / "runs").iterdir()) - before
env = {"SCOOP_PROFILE_DIR": str(pending), "SCOOP_PGO_RECEIVERS": "1"}
run([train, "train"], b"ok\n", **env)
run([train, "empty"], **env)
files = list(pending.rglob("receivers.toml"))
assert len(files) == 2 and any(
    not tomllib.loads(f.read_text())["optimization"]["receivers"] for f in files
)
run(
    [
        *cli,
        "optimize",
        "--data-dir",
        data,
        "-o",
        optimized,
        "--emit",
        "all",
        "--dump-dir",
        work / "ir",
    ]
)
combined = read("merged/receivers.json")
by_location = next(s["types"] for s in combined["sites"] if s["location"] == sites[0]["location"])
assert by_location == {ty: 2 * n for ty, n in sites[0]["types"].items()}, combined
cones = read("optimization.json")["profile_use"]["source_cones"]
assert any(
    c["summary"]["matched_receiver_sites"] >= c["summary"]["consumers"].get("receiver", 0) >= 1
    for c in cones
), cones
mir = next(
    t for p in (work / "ir").rglob("mir.txt") if "ExactReceiver First" in (t := p.read_text())
)
assert mir.count("ExactReceiver First") == 1 and "RecordReceiver" not in mir
assert "dispatch.miss" in mir and "interface Measure[" in mir
for mode in ["train", "reverse", "third"]:
    run([optimized, mode], b"ok\n", SCOOP_GC_STRESS_MOVE="1")
stamp = (data / "merged/receivers.json").stat().st_mtime_ns
run([*cli, "optimize", "--data-dir", data, "-o", optimized])
assert (
    read("merged/receivers.json") == combined
    and (data / "merged/receivers.json").stat().st_mtime_ns == stamp
)
run([train, "exit"], b"ok\n", expected=7, **env)
run([*cli, "optimize", "--data-dir", data, "-o", optimized])
after_exit = read("merged/receivers.json")
exit_types = next(s["types"] for s in after_exit["sites"] if s["location"] == sites[0]["location"])
assert exit_types == {ty: n + (1 if n == 198 else 99) for ty, n in by_location.items()}, exit_types
# An invalid observation is an input error. The successful merge remains published.
saved_profile = (data / "merged/receivers.json").read_bytes()
process_file = files[0]
original = process_file.read_bytes()
try:
    process_file.write_text('[optimization]\nreceivers = ["invalid"]\n')
    diagnostic = run([*cli, "optimize", "--data-dir", data], expected=1)
    assert b"receiver observation" in diagnostic and b"receivers.toml" in diagnostic, diagnostic
    assert (data / "merged/receivers.json").read_bytes() == saved_profile
finally:
    process_file.write_bytes(original)
sys.stdout.buffer.write(b"receiver training passed\n")
