"""Run the young-reference write across actual remembered-set scans."""

import json
import subprocess
import sys

run = subprocess.run([sys.argv[1]], capture_output=True, text=True, check=True)
assert run.stdout == "array fields\n", run.stdout
metrics = json.loads(run.stderr)
assert metrics["minor_collections"] > 0 and metrics["dirty_cards"] > 0, metrics
assert metrics["old_reference_slots"] > 0, metrics
