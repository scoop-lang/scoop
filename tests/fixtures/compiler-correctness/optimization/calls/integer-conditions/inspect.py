"""Check the estimated benefit of specializing a dynamic divisor."""

import json
import sys
from pathlib import Path

report = json.loads(Path(sys.argv[1]).read_text())
if sys.argv[2] == "release":
    functions = {entry["name"]: entry["id"] for entry in report["functions"]}

    def savings(caller):
        return next(
            event["estimate"]["ordinary"]["benefit"]["simplification"]
            for event in report["events"]
            if event["site"]["function"] == functions[caller]
            and event["target"].get("callee")
            == {"kind": "function", "id": functions["quotientAndRemainder"]}
            and event["estimate"] is not None
        )

    # The constant saves both the zero checks and one shared hardware divide.
    assert savings("byTen") >= 12
    assert savings("byRuntime") == 0
