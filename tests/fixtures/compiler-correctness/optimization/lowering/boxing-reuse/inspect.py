"""Count the remaining materializations in the release MIR of each helper."""

import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
mir = path.read_text()
for name, count in {"straight": 1, "joined": 2, "rebound": 2, "zero": 1}.items():
    body = re.search(rf"^  fun {name} @.*?(?=^  fun |\Z)", mir, re.M | re.S)
    assert body, name
    found = len(re.findall(r"^\s*Box$", body[0], re.M))
    assert found == count, (name, found, count)

indices = dict(re.findall(r"^  fun (\S+) @fn(\d+)", mir, re.M))
functions = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:]
for name in ("lazy", "lazyEmpty"):
    body = functions[int(indices[name])]
    assert "block box.allocate" in body and "block box.ready" in body, name
assert "block box.allocate" not in functions[int(indices["dynamic"])]
