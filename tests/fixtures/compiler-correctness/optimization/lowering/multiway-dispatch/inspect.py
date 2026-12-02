"""The MIR terminator retains each target and uses the logical tag or exact integer bits."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1])
dump = mir.read_text()
lir = mir.with_name("lir.txt").read_text()
lir_cases = [
    {int(key) for key in re.findall(r"(\d+):@", line)}
    for line in lir.splitlines()
    if line.startswith("    switch ")
]
for name, bits in {
    "choose": {2**32 - 7, 0, 117},
    "wide": {2**64 - 1, 2**63, 0},
    "unpack": set(range(6)),
}.items():
    body = re.search(rf"^  fun {name} .*?(?=^  fun |\Z)", dump, re.M | re.S)[0]
    switch = re.search(r"^      switch (.+) else bb\d+$", body, re.M)
    assert switch and {int(key) for key in re.findall(r"(\d+):bb", switch[1])} == bits, name
    assert bits in lir_cases, name
loop = re.search(r"^  fun countKeys .*?(?=^  fun |\Z)", dump, re.M | re.S)[0]
assert "      switch " not in loop and loop.count("IntegerCompare equal") >= 3
