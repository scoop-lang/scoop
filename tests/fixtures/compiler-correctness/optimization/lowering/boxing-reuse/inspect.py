"""Count the remaining materializations in the release MIR of each helper."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
for name, count in {"straight": 1, "joined": 2, "rebound": 2, "zero": 1}.items():
    body = re.search(rf"^  fun {name} @.*?(?=^  fun |\Z)", mir, re.M | re.S)
    assert body, name
    found = len(re.findall(r"^\s*Box$", body[0], re.M))
    assert found == count, (name, found, count)
