"""Assert actual call-site choices against MIR and emitted LIR calls."""

import json
import re
import sys
from pathlib import Path

folder, profile = Path(sys.argv[1]), sys.argv[2]
report = json.loads((folder / "optimizations.json").read_text())
mir = (folder / "mir.txt").read_text()
functions = {f["name"]: f["id"] for f in report["functions"]}
external = {f["name"]: f["id"] for f in report["external_callables"]}
lir = re.split(r"(?=^  fun )", (folder / "lir.txt").read_text(), flags=re.M)[1:]


def body(name):
    return re.search(rf"(?ms)^  fun {name} @fn.*?(?=^  fun |\Z)", mir)[0]


def has_call(name, callee):
    found = re.search(rf"call .*external{external[callee]}\b", body(name)) is not None
    assert (
        re.search(rf"call .*external-fn{external[callee]}\b", lir[functions[name]]) is not None
    ) == found
    return found


if profile == "debug":
    for name, callee in [
        ("ordinarySite", "mix"),
        ("hotSite", "mix"),
        ("constantSite", "mix"),
        ("smallSite", "tiny"),
        ("coldSite", "tiny"),
    ]:
        assert has_call(name, callee), name
else:
    assert report["schema"] == 2
    for name, callee, retained in [
        ("ordinarySite", "mix", True),
        ("hotSite", "mix", False),
        ("constantSite", "mix", False),
        ("smallSite", "tiny", False),
        ("coldSite", "tiny", True),
    ]:
        assert has_call(name, callee) == retained, (name, body(name))
        events = [
            e
            for e in report["events"]
            if e["pass"] == "inline"
            and e["site"]["function"] == functions[name]
            and e["target"]
            == {"kind": "direct", "callee": {"kind": "external", "id": external[callee]}}
        ]
        assert events, name
        event = events[-1]
        expected = (
            "caller-growth"
            if name == "ordinarySite"
            else "not-profitable"
            if retained
            else "inlined"
        )
        assert event["outcome"] == expected, event
        estimate = event["estimate"]
        assert estimate["inline_hint"], event
        cost = estimate["ordinary"]
        assert (cost["penalty"] > cost["weighted_benefit"]) == retained, event
        if name == "hotSite":
            assert estimate["heat"]["loop_depth"] == 2 and cost["size"] > 72, event
        if name == "constantSite":
            assert estimate["baseline"]["size"] > 72 and cost["size"] < 12, event
            assert cost["benefit"]["simplification"] < 12, event
        if name == "coldSite":
            assert estimate["heat"]["source"] == "cold-exit" and cost["size"] <= 16, event

    def local_site(caller, target):
        callees = [
            {"kind": "direct", "callee": {"kind": "function", "id": f["id"]}}
            for f in report["functions"]
            if f["name"] == target
        ]
        return next(
            e
            for e in report["events"]
            if e["pass"] == "inline"
            and e["site"]["function"] == functions[caller]
            and len(e["site"]["inline_path"]) == 1
            and e["target"] in callees
            and e["estimate"] is not None
        )

    repeated = local_site("repeated", "Readings.acquire")
    assert repeated["outcome"] == "not-profitable"
    assert repeated["estimate"]["heat"]["loop_depth"] == 0
    # The receiver is already concrete when the retained factory is priced.
    assert repeated["estimate"]["ordinary"]["benefit"]["loop_dispatch"] == 0
    assert (
        local_site("single", "Readings.acquire")["estimate"]["ordinary"]["benefit"]["loop_dispatch"]
        == 0
    )
    assert (
        local_site("ambiguous", "Readings.choose")["estimate"]["ordinary"]["benefit"][
            "loop_dispatch"
        ]
        == 0
    )
    assert not re.search(r"^      call .* interface ", body("repeated"), re.M)
    assert re.search(r"^      call .* interface ", body("ambiguous"), re.M)
    # A for loop lowered through the same producer/receiver protocol.
    assert not re.search(r"^      call .* interface ", body("arraySum"), re.M)
    assert local_site("arraySum", "iterator")["outcome"].startswith("inlined")
    assert local_site("arraySum", "next")["outcome"].startswith("inlined")
