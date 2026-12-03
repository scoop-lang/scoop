"""Physical closure payload and root positions are identical in both profiles."""

import re
import sys
from pathlib import Path

dump = Path(sys.argv[1])
mir = dump.read_text()
lir = dump.with_name("lir.txt").read_text()
layouts = re.findall(
    r"^  layout \$Closure\$lambda\d+ size=(\d+) align=8 refs=\[([^]]+)\]", lir, re.M
)
assert sorted(layouts) == [("32", "24"), ("48", "24, 32")], layouts
assert "Type (Cell, Cell, Long)" in mir
