"""Check real precompiled Lucide resources and an independently extended library."""

import subprocess
import sys
from pathlib import Path

from catalog import catalog

work = Path(sys.argv[1])
zero, one, all_icons, expanded = map(Path, sys.argv[2:])
assets = {path.stem: path.read_bytes() for path in (work / "library/assets").glob("*.svg")}
original = {name: data for name, data in assets.items() if name != "added-probe"}
baseline = catalog(work / "baseline", original)
extension = catalog(work / "dump", assets)
for binary, resources, used, (objects, getters) in (
    (zero, original, set(), baseline),
    (one, original, {"search"}, baseline),
    (all_icons, original, set(original), baseline),
    (expanded, assets, {"search"}, extension),
):
    data = binary.read_bytes()
    has_symbol_table = True
    if data.startswith(b"MZ"):
        # Microsoft link omits the COFF symbol table; image registration IDs remain.
        pe = int.from_bytes(data[60:64], "little")
        has_symbol_table = int.from_bytes(data[pe + 16 : pe + 20], "little") != 0
    for name, payload in resources.items():
        present = name in used
        assert data.count(payload) == int(present), (binary, name)
        symbol = objects[name]
        if has_symbol_table:
            assert (symbol.encode() + b"\0" in data) == present, (binary, symbol)
            registration = symbol.replace("$io$", "$ir$")
            assert (registration.encode() + b"\0" in data) == present, (binary, registration)
        assert data.count(bytes.fromhex(symbol.rsplit("$", 1)[1])) == int(present), (binary, symbol)
        if not present:
            getter = getters[name]
            assert getter["symbol"].encode() + b"\0" not in data, (binary, name)
            assert bytes.fromhex(getter["body"]) not in data, (binary, name)
    result = subprocess.run([str(binary)], capture_output=True, text=True, check=True, timeout=30)
    expected = ""
    if binary in (one, expanded):
        expected = "true\n"
    elif binary == all_icons:
        expected = f"{sum(len(assets[name]) for name in original)}\n"
    assert result.stdout == expected and result.stderr == "", result

sys.stdout.buffer.write(b"Lucide keeps only referenced SVGs, getters and registrations\n")
