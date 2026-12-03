"""Write the physical signatures exercised by the small-value ABI programs."""

import json
import re
import sys
from pathlib import Path

role, directory, destination = sys.argv[1:4]
dump = Path(directory)
lir = (dump / "lir.txt").read_text(encoding="utf-8")
if role == "native":
    signatures = dict(re.findall(r"^  extern ef\d+ \S+ @(small_\w+)(\(.*)$", lir, re.M))
else:
    names = {
        "provider": ["changeParts", "identity", "floats", "registers", "Worker.apply"],
        "consumer": ["dispatch", "generic"],
    }[role]
    symbols = json.loads((dump / "symbols.json").read_text(encoding="utf-8"))["symbols"]
    functions = dict(re.findall(r"^  fun @([^ (]+)(\(.*)$", lir, re.M))
    signatures = {
        item["name"]: functions[item["symbol"]]
        for item in symbols
        if item["name"] in names and item.get("symbol") in functions
    }
    if missing := set(names) - signatures.keys():
        sys.exit(f"missing {role} ABI signatures: {sorted(missing)}")

if role == "consumer":
    bodies = {
        match[1]: match[0]
        for match in re.finditer(r"^  fun @(\S+?)\(.*?(?=^  fun |\Z)", lir, re.M | re.S)
    }
    named = {
        item["name"]: bodies[item["symbol"]] for item in symbols if item.get("symbol") in bodies
    }
    for name in ("forwardWide", "checkedWide"):
        body = named[name]
        slot = re.search(r"local %(\d+) [^\n]* incoming sret", body)[1]
        assert re.search(rf" local{slot} = sig=indirect\d+ \(sret [^\n]* external-fn", body), name
        assert f"    ret local{slot}\n" in body, name
    assert re.search(r"^    ret t\d+$", named["checkedSmall"], re.M)
    last = named["lastReadWide"]
    source = re.search(r"local %(\d+) r: struct", last)[1]
    calls = re.findall(r"dispatch\[Closure:\d+\] [^\n]*, indirect local(\d+)\)", last)
    assert len(calls) == 2 and calls[1] == source, calls
    if sys.argv[4] == "x86_64":  # SysV creates both outgoing stack copies.
        assert calls[0] == source
    else:
        assert calls[0] != source and f"store local{source} -> local{calls[0]}" in last

# Struct ordinals belong to the producing Cone. The caller and callee agree on the
# lowered parts, offsets, alignment and passing mode recorded in the signature.
with Path(destination).open("w", encoding="utf-8", newline="\n") as output:
    for name, signature in sorted(signatures.items()):
        output.write(name + re.sub(r"\bstruct\d+\b", "struct", signature) + "\n")
