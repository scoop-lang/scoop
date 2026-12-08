"""Count dispatch sites separately on the proven path and its fallback."""

import re
import sys
from pathlib import Path


def functions(path):
    return {
        part.split()[1]: part
        for part in re.split(r"(?=^  fun )", Path(path).read_text(), flags=re.M)[1:]
    }


default, off = map(functions, sys.argv[1:])
assert default["viaGuard"].count("interface Op[0]") == 1
assert "FieldAccess" in default["viaGuard"] and "IsInstance Plus" in default["viaGuard"]
assert off["viaGuard"].count("interface Op[0]") == 2
assert "interface Op[0]" not in default["inverted"] and "FieldAccess" in default["inverted"]
for name in ("changed", "joined", "openGuard"):
    assert "interface Op[0]" in default[name], name
