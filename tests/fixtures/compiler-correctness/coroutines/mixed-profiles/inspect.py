"""Check physical saved-slot reuse and clearing in the shared generic driver."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
driver = re.search(r"^  fun packed\$drive .*?(?=^  fun |\Z)", mir, re.M | re.S)[0]
blocks = dict(re.findall(r"^    bb\d+ (\S+)[^\n]*\n(.*?)(?=^    bb\d+ |\Z)", driver, re.M | re.S))


def restored(block, name):
    return re.search(
        rf"assign {name}\n\s+Type String\n\s+EnumField v1 f0\n"
        r"\s+Type CoroutineSlot<String>\n\s+FieldAccess (\d+)\n",
        block,
    )[1]


first = restored(blocks["coroutine.resume.1"], "first")
second = restored(blocks["coroutine.resume.2"], "second")
both = restored(blocks["coroutine.resume.1"], "both")
assert first == second
assert both != first and restored(blocks["coroutine.resume.2"], "both") == both
for site in (1, 2):
    for exit_name in ("resume", "failure", "registered_success", "registered_failure"):
        block = blocks[f"coroutine.{exit_name}.{site}"]
        assert re.search(
            rf"field_set {first}\n\s+Type CoroutineFrame<packed>\n\s+Local \$frame\n"
            r"\s+Type CoroutineSlot<String>\n\s+VariantConstruct CoroutineSlot<String> v0",
            block,
        )
