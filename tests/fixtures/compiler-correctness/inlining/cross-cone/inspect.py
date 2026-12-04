"""Check the actual allocations in the consumer of the precompiled provider."""

import re
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_text()
functions = dict(re.findall(r"^  fun (\S+) [^\n]+\n(.*?)(?=^  fun |\Z)", source, re.M | re.S))
assert ("ClassAlloc Cursor" in functions["localCursor"]) == (sys.argv[2] == "debug")
assert "ClassAlloc Cursor" in functions["escapedCursor"]
assert "external" in functions["observedStarts"]
