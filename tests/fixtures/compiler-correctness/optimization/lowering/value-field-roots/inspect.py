"""Check normal, unwind and by-value argument obligations at specific calls."""

import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
functions = dict(re.findall(r"^  fun (\S+) @fn(\d+)", path.read_text(), re.M))
bodies = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:]
first = bodies[int(functions["fieldAfterGc"])]
root = re.search(
    r"call .*live=\[local(\d+):ptr<managed>@0\].*runtime @scoop_rt_gc_collect\(\)", first
)
assert root and f"ret local{root[1]}\n" in first
assert re.search(rf"poll .*live=\[local{root[1]}:ptr<managed>@0\]", first)
assert re.search(r"poll .*live=\[param0:struct\d+@0\+8\]", bodies[int(functions["exceptional"])])
assert "param0:refs[0, 8]:normal+unwind" in bodies[int(functions["exceptional"])]
whole = bodies[int(functions["passWhole"])]
assert re.search(r"live=\[param0:struct\d+@0\+8,.*runtime @scoop_rt_gc_collect", whole)
assert re.search(r"live=\[local\d+:struct\d+@0\+8,.*:call-only\].*indirect<", whole)
