"""An unexposed path needs only the value fields used on that path."""

import re
import sys
from pathlib import Path

text = Path(sys.argv[1]).read_text()
if sys.argv[2] == "release":
    body = re.search(r"^  fun coldAddress .*?(?=^  fun )", text, re.M | re.S)[0]
    blocks = re.split(r"(?=^    bb\d+ )", body, flags=re.M)[1:]
    addressed = [b for b in blocks if "AddressOf" in b]
    assert addressed and "AddressOf" not in blocks[0]
    slots = set(re.findall(r"AddressOf (\$address\.\d+)", body))
    assert len(slots) == 1 and body.count(f"AddressOf {next(iter(slots))}") == 2
    assert any("return" in b and "$address." not in b and "AddressOf" not in b for b in blocks)
