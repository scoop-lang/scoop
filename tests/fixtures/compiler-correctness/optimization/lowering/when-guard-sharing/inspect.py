"""Each source guard appears once on the ordered failure chain."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
callee = re.search(r"^  fun accept (@fn\d+)\(", mir, re.M)[1]
body = re.search(r"^  fun guarded .*?(?=^  fun |\Z)", mir, re.M | re.S)[0]
assert body.count(f"= {callee} direct") == 6
assert body.count("IntegerLiteral Int value=0 ") == 1
