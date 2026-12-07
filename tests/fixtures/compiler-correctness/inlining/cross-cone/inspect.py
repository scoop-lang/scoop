"""Check the actual allocations in the consumer of the precompiled provider."""

import re
import sys
from pathlib import Path

dump, profile, export_ir = sys.argv[1:]
source = Path(dump).read_text()
functions = dict(re.findall(r"^  fun (\S+) [^\n]+\n(.*?)(?=^  fun |\Z)", source, re.M | re.S))
can_inline_accessors = profile == "release" and export_ir != "off"
assert ("ClassAlloc Cursor" in functions["localCursor"]) == (not can_inline_accessors)
assert "ClassAlloc Cursor" in functions["escapedCursor"]
assert "external" in functions["observedStarts"]
