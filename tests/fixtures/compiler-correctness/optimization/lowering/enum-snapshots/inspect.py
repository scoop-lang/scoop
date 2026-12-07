"""Check independent evaluations and repeated matches of one snapshot."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
functions = {
    match[1]: match[0]
    for match in re.finditer(r"^  fun (\S+) @fn\d+.*?(?=^  fun |\Z)", mir, re.M | re.S)
}
for name in ("rechecked", "repeated"):
    assert functions[name].count("VariantTest ") == 1, name
    assert functions[name].count("VariantPayloadProject ") == 1, name
for op in ("VariantConstruct ", "VariantTest ", "VariantPayloadProject "):
    assert op not in functions["constructed"], op
assert functions["independent"].count("VariantTest ") == 2
