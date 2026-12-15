"""Build the browser's directory from registry object keys, preserving optional display hints.

Run with the registry root as the argument. No package names, versions, targets or
archive paths are configured here. Only keys present in packages/ can be included.
"""

import json
import re
import sys
from pathlib import Path

CATALOG = "packages.json"
MARKER = b'<meta name="scoop-registry-catalog" content="packages.json">'
_COORD_PART = r"[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)*"
_INDEX = re.compile(rf"packages/{_COORD_PART}/{_COORD_PART}\.json")


def render_catalog(keys, previous=None):
    hints = {}
    if previous is not None:
        old = json.loads(previous)
        if (
            not isinstance(old, dict)
            or old.get("schema") != 1
            or not isinstance(old.get("packages"), list)
        ):
            raise ValueError(
                "Unrecognized browser directory. Check packages.json before publishing."
            )
        hints = {
            e["path"]: e
            for e in old["packages"]
            if isinstance(e, dict) and isinstance(e.get("path"), str)
        }
    entries = []
    for key in sorted({k for k in keys if _INDEX.fullmatch(k)}):
        # The previous directory supplies UI metadata only, never membership.
        info = hints.get(key, {})
        entry = {"path": key}
        for field in ("description", "category", "icon", "color"):
            if isinstance(info.get(field), str):
                entry[field] = info[field]
        entries.append(entry)
    document = {"schema": 1, "packages": entries}
    return (json.dumps(document, ensure_ascii=False, indent=2) + "\n").encode()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 registry_catalog.py <registry-root>")
    root = Path(sys.argv[1]).resolve(strict=True)
    if json.loads((root / "config.json").read_bytes()).get("format") != 2:
        raise SystemExit("Expected a format 2 registry.")
    if not (root / "packages").is_dir():
        raise SystemExit("Missing packages/ directory. Use the complete registry root.")
    output = root / CATALOG
    keys = (p.relative_to(root).as_posix() for p in root.glob("packages/*/*.json") if p.is_file())
    new = render_catalog(keys, output.read_bytes() if output.is_file() else None)
    tmp = root / (CATALOG + ".tmp")
    tmp.write_bytes(new)
    tmp.replace(output)
    print(f"Generated {output} with {len(json.loads(new)['packages'])} packages.")
