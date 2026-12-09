"""Expose the producer's actual dependency artifacts to the standalone consumer."""

import json
import os
import sys
from pathlib import Path

root = Path(sys.argv[1])
for dependency in json.load(sys.stdin)["dependencies"]:
    coordinate = dependency["coordinate"]
    path = root / coordinate["group"] / coordinate["name"] / coordinate["version"] / "cone.slib"
    path.parent.mkdir(parents=True, exist_ok=True)
    source = dependency["path"]
    if isinstance(source, dict):
        source = os.fsdecode(bytes.fromhex(source["hex"]))
    path.symlink_to(source)
