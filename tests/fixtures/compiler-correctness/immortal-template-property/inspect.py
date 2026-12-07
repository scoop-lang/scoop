"""Check that the consumer imports the same three objects emitted by the provider."""

import sys
from pathlib import Path

dumps = [file.read_text().splitlines() for file in Path(sys.argv[1]).rglob("lir.txt")]
assert len(dumps) == 2, len(dumps)
for provider, consumer in (dumps, reversed(dumps)):
    definitions = {row.split()[1] for row in provider if row.startswith("  global @scoop$1$io$")}
    imports = {
        row.split()[1]: row.split()[2]
        for row in consumer
        if row.startswith("  imported_immortal @")
    }
    shared = definitions & imports.keys()
    if len(shared) == 3 and len({imports[name] for name in shared}) == 1:
        break
else:
    raise AssertionError("missing byte table or tuple member in consumer's provider imports")
