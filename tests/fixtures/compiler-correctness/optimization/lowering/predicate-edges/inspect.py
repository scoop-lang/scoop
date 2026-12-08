"""Compare the reachable branch graph, including known and default switch edges."""

import re
import sys
from pathlib import Path


def functions(path):
    return {
        part.split()[1]: part
        for part in re.split(r"(?=^  fun )", Path(path).read_text(), flags=re.M)[1:]
    }


def blocks(body):
    return dict(re.findall(r"^    (bb\d+) [^\n]*\n(.*?)(?=^    bb|\Z)", body, re.M | re.S))


def reachable(graph):
    seen = set()
    pending = ["bb0"]
    while pending:
        block = pending.pop()
        if block not in seen:
            seen.add(block)
            pending.extend(re.findall(r"\bbb\d+\b", graph[block]))
    return seen


threaded, basic = map(functions, sys.argv[1:])
for mode, expected in ((threaded, 1), (basic, 2)):
    graph = blocks(mode["diamond"])
    assert sum("      branch " in graph[key] for key in reachable(graph)) == expected

# The first switch has three exact cases. Its default keeps the second switch
# reachable because it includes both 7 and other unknown values.
def incoming_switch(body):
    graph = blocks(body)
    second = [key for key in reachable(graph) if "      switch " in graph[key] and key != "bb0"]
    assert len(second) == 1, second
    return sum(len(re.findall(rf"\b{second[0]}\b", graph[key])) for key in reachable(graph))


assert incoming_switch(threaded["switches"]) < incoming_switch(basic["switches"])
