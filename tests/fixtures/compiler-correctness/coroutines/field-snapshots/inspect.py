"""Count actual scanned frame slots and check the projected value restored by each driver."""

import re
import sys
from pathlib import Path

dump = Path(sys.argv[1])
mir = dump.read_text()
lir = dump.with_name("lir.txt").read_text()


def frame(name):
    match = re.search(
        rf"^  layout CoroutineFrame<{name}> size=(\d+) align=\d+ refs=\[([^]]*)\]", lir, re.M
    )
    assert match, name
    return int(match[1]), len(match[2].split(", "))


whole_bytes, whole_refs = frame("caught")
for function, source in [("idAfter", "m"), ("localAfter", "msg")]:
    size, refs = frame(function)
    assert size < whole_bytes and refs == whole_refs - 1, function
    driver = re.search(rf"^  fun {function}\$drive @.*?(?=^  fun |\Z)", mir, re.M | re.S)
    assert driver and f"Local {source}.field.0\n" in driver[0], function
