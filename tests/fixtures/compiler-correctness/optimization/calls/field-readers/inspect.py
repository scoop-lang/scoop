"""Check the retained calls, their scalar arguments, and identity-observing alternatives."""

import re
import sys
from pathlib import Path

mir = Path(sys.argv[1]).read_text()
functions = re.split(r"(?=^  fun )", mir, flags=re.M)[1:]


def body(name):
    return next(part for part in functions if part.startswith(f"  fun {name} @"))


for name in ("freshLocal", "freshAcross", "nestedLocal"):
    assert "ClassAlloc" not in body(name), name
for name in ("freshReturned", "freshSaved", "freshNested", "opaqueConstructor"):
    assert "ClassAlloc" in body(name), name
workers = [part for part in functions if ".$fields @" in part.splitlines()[0]]
assert len(workers) == 4
assert any(
    ": Sample" not in part.splitlines()[0]
    and ": Long" in part.splitlines()[0]
    and ": String" in part.splitlines()[0]
    for part in workers
)
assert "Sample" not in body("valueReader").split(" direct ")[-1].splitlines()[0]
for part in workers:
    header = part.splitlines()[0]
    assert ": Pair" not in header
    target = re.search(r"@fn(\d+)\(", header)[1]
    assert f"= @fn{target} direct" in part
    if header.startswith("  fun partial.$fields"):
        assert "(ignored: Long, more: Long, next: Sample<String>, depth: Long)" in header
        assert re.findall(r"FieldAccess (\d+)", part) == ["2"]
    else:
        assert "FieldAccess" not in part

lookup = body("lookup.$result")
worker = re.search(r"@fn(\d+)\(", lookup)[1]
assert "-> (String, Boolean)" in lookup.splitlines()[0]
for name in ("lookupTag", "lookupText"):
    assert f"= @fn{worker} direct" in body(name)
assert "VariantConstruct Lookup" in body("lookup")
assert "-> Boolean" in body("position.$result").splitlines()[0]

borrowed = body("readWords.$borrow0")
worker = re.search(r"@fn(\d+)\(", borrowed)[1]
assert "(v: Ptr<Words>" in borrowed.splitlines()[0]
assert f"= @fn{worker} direct" in borrowed
assert body("useTwice").count(f"= @fn{worker} direct") == 2
assert body("useTwice").count("BorrowArgument v") == 2
assert "AddressOf v" in body("changedPlace")
assert f"= @fn{worker} direct" not in body("changedPlace")
assert not any(part.startswith("  fun writesOwn.$borrow") for part in functions)
