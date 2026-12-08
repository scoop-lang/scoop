"""A bounded entry poll is reached on entry and bypassed by every back edge."""

import re
import sys
from pathlib import Path


def functions(path):
    return {
        part.split()[1]: part
        for part in re.split(r"(?=^  fun )", Path(path).read_text(), flags=re.M)[1:]
    }


bounded, each = map(functions, sys.argv[1:])
for name in ("small", "edge", "descending"):
    body = bounded[name]
    entry = re.search(r"^    (bb\d+) poll\.entry\.\d+ <loop-header-poll>\n      goto (bb\d+)", body, re.M)
    assert entry and body.count(" <loop-header-poll>") == 1, name
    poll, test = entry.groups()
    assert body.count(f"goto {poll}\n") == 1 and body.count(f"goto {test}\n") >= 2, name
    assert "poll.entry." not in each[name] and " <loop-header-poll>" in each[name], name
# An earlier constant fold has already removed the back edge in the zero-trip case.
for mode in (bounded, each):
    zero = mode["zero"]
    poll = re.search(r"^    (bb\d+) [^\n]+ <loop-header-poll>", zero, re.M)[1]
    assert zero.count(" <loop-header-poll>") == 1 and zero.count(f"goto {poll}\n") == 1
assert "poll.clamp." in bounded["large"]
for name in ("collects", "wrap"):
    assert "poll.entry." not in bounded[name] and " <loop-header-poll>" in bounded[name], name
assert "poll.entry." in bounded["nested"] and bounded["nested"].count(" <loop-header-poll>") >= 2
