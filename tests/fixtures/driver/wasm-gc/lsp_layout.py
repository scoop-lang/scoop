"""Compare the editor's ranges and errors with the compiler layout diagnostics."""

import json
import subprocess
import sys
from pathlib import Path

lsp, project, sysroot = sys.argv[1:]
source = Path(project, "src/main.scoop")
result = subprocess.run(
    [
        lsp,
        "query",
        "diagnostics",
        source,
        "--project",
        project,
        "--sysroot",
        sysroot,
        "--target",
        "wasm32-unknown-wasmgc",
        "--format",
        "json",
    ],
    capture_output=True,
    check=True,
)
assert not result.stderr, result.stderr
response = json.loads(result.stdout)
assert response["positionEncoding"] == "utf-32" and response["rangeBase"] == 0
(document,) = response["result"]
text = source.read_bytes()


def position(byte_offset):
    prefix = text[:byte_offset].decode("utf-8")
    return prefix.count("\n"), len(prefix.rpartition("\n")[2])


def span(diagnostic):
    r = diagnostic["range"]
    return tuple((r[side]["line"], r[side]["character"]) for side in ("start", "end"))


expected = sorted(
    (d["code"], d["message"], (position(d["origin"]["start"]), position(d["origin"]["end"])))
    for d in json.loads(Path(__file__).with_name("layout.json").read_text(encoding="utf-8"))
)
actual = sorted((d["code"], d["message"], span(d)) for d in document["diagnostics"])
assert actual == expected, (actual, expected)
