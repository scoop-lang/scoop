"""Generate the largest byte tag and the first tag that needs two bytes."""

import sys
from pathlib import Path

source = ["package dev.tags.provider"]
for name, count in (("Six", 6), ("ByteTag", 256), ("WideTag", 257)):
    variants = ", ".join(f"V{i}" for i in range(count))
    source.extend(
        [
            f"public enum {name} {{ {variants} }}",
            f"public val last{name}: {name} = {name}.V{count - 1}",
            f"public fun choose{name}(b: Boolean): {name} {{",
            f"    gcCollect(); return if (b) last{name} else {name}.V0",
            "}",
        ]
    )
output = Path(sys.argv[1]) / "src" / "tags.scoop"
output.parent.mkdir(exist_ok=True)
output.write_text("\n".join(source) + "\n")
