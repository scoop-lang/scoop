"""Compare the same functions and calls at three optimizer settings."""

import json
import re
import sys
from pathlib import Path


def read(path):
    dump = Path(path)
    report = json.loads(dump.with_name("optimizations.json").read_bytes())
    functions = {
        match[1]: match[0]
        for match in re.finditer(
            r"^  fun (\S+) [^\n]*\n.*?(?=^  fun |\Z)", dump.read_text(), re.M | re.S
        )
    }
    return functions, report


def reachable(body):
    blocks = dict(re.findall(r"^    bb(\d+) [^\n]*\n(.*?)(?=^    bb|\Z)", body, re.M | re.S))
    seen = set()
    stack = ["0"]
    while stack:
        block = stack.pop()
        if block not in seen:
            seen.add(block)
            for edge in re.findall(r"^      (?:goto|branch) (.*)$", blocks[block], re.M):
                stack.extend(re.findall(r"bb(\d+)", edge))
    return len(seen)


low, low_report = read(sys.argv[1])
medium, mid_report = read(sys.argv[2])
default, default_report = read(sys.argv[3])
assert not low_report["passes"]["inline"] and not low_report["passes"]["allocation-elision"]
assert "calls=direct" in mid_report["optimizer"] and "poll=16" in mid_report["optimizer"]
assert "cfg=threaded" in default_report["optimizer"]
assert "interface Operation[" in low["known"] and "interface Operation[" not in medium["known"]
assert re.search(r"call .* = @fn\d+ direct", medium["known"])
assert "call " not in default["known"] and "ClassAlloc Add" not in default["known"]
assert all("interface Operation[" in fs["mixed"] for fs in (low, medium, default))
assert "materialize." not in medium["publish"] and "materialize." in default["publish"]
assert "poll.full." not in low["rawSum"]
for funcs, n in [(medium, 16), (default, 64)]:
    assert "poll.full." in funcs["rawSum"] and f"Long value={n} " in funcs["rawSum"]
    assert "PtrLoad Int8" in funcs["rawSum"] and "poll.full." not in funcs["collecting"]
assert reachable(default["diamond"]) < reachable(medium["diamond"])
