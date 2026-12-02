"""Check partial stores and the cases that must write the complete snapshot."""

import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
functions = {
    m[1]: (int(m[2]), m[0])
    for m in re.finditer(r"^  fun (\S+) @fn(\d+).*?(?=^  fun |\Z)", path.read_text(), re.M | re.S)
}
lir = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:]
for name, field in (("privateUpdate", 0), ("privateReference", 1)):
    i, mir = functions[name]
    assert re.findall(r"array_set MutableArray<Element> field (\d+)", mir) == [str(field)]
    assert re.search(rf"array_set [^\n]+ field {field}$", lir[i], re.M)
for name in ("shared", "aliased", "different"):
    assert "field " not in "".join(re.findall(r"array_set [^\n]*", functions[name][1])), name

assert re.findall(r"array_set MutableArray<Many> field (\d+)", functions["twoChanges"][1]) == [
    "0",
    "1",
]
