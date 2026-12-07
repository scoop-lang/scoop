"""Check individual surviving call edges and their entry polls."""

import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
ids = dict(re.findall(r"^  fun (\S+) @fn(\d+)", path.read_text(), re.M))
bodies = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:]


def body(name):
    return bodies[int(ids[name])]


def calls(caller, callee, protocol):
    return re.findall(rf"^    {protocol}[^\n]* local-fn{ids[callee]}\([^\n]*", body(caller), re.M)


assert "    poll " not in body("mix")
assert "    poll " not in body("chain")
assert calls("chain", "mix", "call no-gc-")
assert "    poll " in body("repeated")
assert len(calls("repeated", "mix", "call no-gc-")) == 3
assert calls("held", "mix", "call no-gc-")
assert re.search(r"call managed-.*live=\[param0:[^]]+\].* @scoop_rt_gc_collect", body("collecting"))
assert " unwind " in calls("guarded", "mix", "invoke no-gc-")[0]
assert "roots=[param0:unwind]" in calls("guarded", "collecting", "invoke managed-")[0]
assert re.search(r"call managed-.*dispatch\[Interface:", body("dispatch"))
assert calls("recursive", "recursive", "call managed-")
assert "    poll " not in body("genericMix")
assert calls("genericCaller", "genericMix", "call managed-")
