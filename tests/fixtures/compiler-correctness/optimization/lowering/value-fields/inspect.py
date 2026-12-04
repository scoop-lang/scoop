"""Check the optimized MIR of copy updates by logical field index."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
functions = {
    match[1]: match[0]
    for match in re.finditer(r"^  fun (\S+) @fn\d+.*?(?=^  fun |\Z)", mir, re.M | re.S)
}
for name in ("projected", "chained", "loopFields"):
    assert "StructConstruct" not in functions[name], name
loop = functions["loopFields"]
fields_written = re.findall(r"^      assign \$value\.\d+\.field\.(\d+)$", loop, re.M)
assert set(fields_written) == {"0"}, fields_written
assert "field.2" not in loop
after_collect = functions["savedField"].split("call @scoop_rt_gc_collect direct")[1]
assert after_collect.count("Local x\n") == 2
assert after_collect.count("FieldAccess") == 1
