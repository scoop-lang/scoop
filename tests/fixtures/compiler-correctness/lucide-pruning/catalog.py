"""Read one build's asset symbols and generate a consumer of its full public icon set."""

import json
import re
import sys
from pathlib import Path


def catalog(dump, assets):
    objects = {}
    getters = {}
    for path in dump.glob("*/lir.txt"):
        for symbol, value in re.findall(
            r'^  global @(scoop\$1\$io\$[0-9a-f]{64}) = (".+")$',
            path.read_text(encoding="utf-8"),
            re.MULTILINE,
        ):
            payload = json.loads(value).encode()
            for name, expected in assets.items():
                if payload == expected:
                    assert name not in objects
                    objects[name] = symbol
    for path in dump.glob("*/symbols.json"):
        report = json.loads(path.read_text(encoding="utf-8"))
        for entry in report["symbols"]:
            declaration = entry.get("declaration")
            if declaration and declaration["source"]["cone"] == report["cone"]:
                source = declaration["source"]["path"]
                if source.startswith("src/generated/"):
                    name = Path(source).stem
                    if name in assets:
                        assert name not in getters
                        getters[name] = entry

    assert objects.keys() == assets.keys(), objects.keys()
    assert getters.keys() == assets.keys(), getters.keys()
    return objects, getters


if __name__ == "__main__":
    work = Path(sys.argv[1])
    assets = {p.stem: p.read_bytes() for p in (work / "library/assets").glob("*.svg")}
    _, getters = catalog(work / "baseline", assets)
    names = ", ".join(getters[name]["name"] for name in sorted(assets))
    source = work / "all/src/main.scoop"
    source.parent.mkdir(parents=True, exist_ok=True)
    source.write_text(
        "package dev.lucidepruning.all\nimport scoop.icons.lucide.*\n\n"
        "fun main() {\n"
        f"    val assets = [{names}]\n"
        "    var bytes = 0L\n"
        "    for (asset in assets) bytes += asset.source.byteLength\n"
        "    println(bytes)\n}\n",
        encoding="utf-8",
    )
