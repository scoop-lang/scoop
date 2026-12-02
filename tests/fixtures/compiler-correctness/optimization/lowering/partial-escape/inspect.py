"""Check conditional materialization and reference recovery on the allocating edge."""

import json
import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
mir = path.read_text()
ids = dict(re.findall(r"^  fun (\S+) @fn(\d+)", mir, re.M))
bodies = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:]
report = json.loads(path.with_name("optimizations.json").read_bytes())
sunk = {
    event["site"]["function"]
    for event in report["events"]
    if event["pass"] == "allocation-elision"
    and event["outcome"]["reason"] == "materialized-on-escape"
}
for name in ("readOrPublish", "aliases", "construction", "inlineCalls"):
    assert int(ids[name]) in sunk, name
    body = bodies[int(ids[name])]
    assert "block scalar.exit." in body and "block materialize." in body, name

projected = bodies[int(ids["readOrPublish"])].split("  block materialize.")[1]
root = re.search(r"live=\[local(\d+):ptr<managed>@0\].* @scoop_rt_alloc", projected)
assert root and re.search(rf"heap_store .* local{root[1]}$", projected, re.M)

for name in ("leaksInInit", "withRelease"):
    assert int(ids[name]) not in sunk
    assert "@scoop_rt_alloc" in bodies[int(ids[name])]
