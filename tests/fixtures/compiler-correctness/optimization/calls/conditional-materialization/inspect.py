"""The heap and field entries agree on identity across calls and loop iterations."""

import re
import sys
from pathlib import Path


def functions(path):
    return {
        part.split()[1]: part
        for part in re.split(r"(?=^  fun )", Path(path).read_text(), flags=re.M)[1:]
    }


default, local = map(functions, sys.argv[1:])
worker = default["reader.$fields"]
target = re.search(r"@fn(\d+)\(", worker)[1]
assert f"= @fn{target} direct" in default["fresh"]
assert "ClassAlloc Cell" not in default["fresh"]
assert "ClassAlloc Cell" in worker and "field_set" in worker
assert "cell: Cell" not in worker.splitlines()[0]
for name in ("readAfter", "repeated"):
    assert "ClassAlloc Cell" in default[name], name
assert "ClassAlloc Cell" in local["fresh"] and "reader.$fields" not in local
