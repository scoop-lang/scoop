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

    function = int(re.search(r"^  fun iterationSlots @fn(\d+)", text, re.M)[1])
    lir = Path(sys.argv[1]).with_name("lir.txt").read_text()
    lowered = re.split(r"^  fun ", lir, flags=re.M)[function + 1]
    loop = lowered.split("  block while.body.", 1)[1]
    calls = [line for line in loop.splitlines() if "dispatch[Closure:" in line]
    returned = re.search(r"(local\d+) = sig=.*?sret ", calls[0])[1]
    assert f"indirect {returned})" in calls[1], calls[:2]

    function = int(re.search(r"^  fun borrowedIteration @fn(\d+)", text, re.M)[1])
    lowered = re.split(r"^  fun ", lir, flags=re.M)[function + 1]
    producer = next(line for line in lowered.splitlines() if "dispatch[Closure:" in line)
    returned = re.search(r"(local\d+) = sig=.*?sret ", producer)[1]
    assert lowered.count(f"local_address {returned} : ptr") == 2, lowered
