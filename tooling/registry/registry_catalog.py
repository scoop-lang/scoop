"""Merge a PM-generated package entry into the current static search directory."""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

CATALOG = "packages.json"
MARKER = b'<meta name="scoop-registry-catalog" content="packages.json">'
_COORD_PART = r"[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)*"
INDEX = re.compile(rf"packages/{_COORD_PART}/{_COORD_PART}\.json")


def catalog(data):
    if data is None:
        return {"schema": 1, "packages": []}
    document = json.loads(data)
    if (
        not isinstance(document, dict)
        or document.get("schema") != 1
        or document.get("search", 1) != 1
        or not isinstance(document.get("packages"), list)
        or any(
            not isinstance(p, dict) or not isinstance(p.get("path"), str)
            for p in document["packages"]
        )
    ):
        raise ValueError("Unrecognized packages.json format")
    return document


def merge(previous, fragment, key):
    entries = {item["path"]: item for item in previous["packages"]}
    if len(fragment["packages"]) != 1 or fragment["packages"][0]["path"] != key:
        raise ValueError(f"expected a single catalog entry for {key}")
    entries[key] = fragment["packages"][0]
    previous["packages"] = [entries[path] for path in sorted(entries)]
    return encode(previous)


def encode(document):
    return json.dumps(document, ensure_ascii=False, separators=(",", ":")).encode()


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 registry_catalog.py <registry-root>")
    root = Path(sys.argv[1]).resolve(strict=True)
    subprocess.run(
        [os.environ.get("SCOOP_PM", "scoop-pm"), "registry", "reindex", "--root", root],
        check=True,
    )
    output = root / CATALOG
    print(f"Generated {output} with {len(catalog(output.read_bytes())['packages'])} packages.")
