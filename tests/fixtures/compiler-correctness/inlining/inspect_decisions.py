"""Inspect only the ordinary calls whose inlining decisions the program exercises."""

import json
import re
import sys
from pathlib import Path

path, suite, profile = sys.argv[1:]
source = Path(path).read_text(encoding="utf-8")
functions = {
    name: (identity, body)
    for name, identity, body in re.findall(
        r"^  fun (\S+) (@fn\d+)\([^\n]*\n((?:    [^\n]*\n)*)", source, re.M
    )
}


def check_call(caller, target, retained):
    calls = re.findall(
        r"^\s*call (?:[^\n]* = )?(@fn\d+|external\d+) direct\b", functions[caller][1], re.M
    )
    if target == "external":
        # externalBody contains a single provider call, to ordinary().
        found = any(call.startswith("external") for call in calls)
    else:
        found = functions[target][0] in calls
    if found != retained:
        sys.exit(f"{caller} -> {target} in {profile}: expected retained={retained}, found {calls}")


debug = profile == "debug"
if suite == "artifacts":
    check_call("locallyInstantiated", "generic", debug)
    check_call("externalBody", "external", debug)
    if debug:
        check_call("hintedMixSite", "external", True)
    else:
        report = json.loads(Path(path).with_name("optimizations.json").read_text())
        local = {f["id"]: f["name"] for f in report["functions"]}
        external = {f["id"]: f["name"] for f in report["external_callables"]}
        sites = {}
        for event in report["events"]:
            estimate = event.get("estimate")
            if event["pass"] != "inline" or not estimate or len(event["site"]["inline_path"]) != 1:
                continue
            callee = event["target"].get("callee", {})
            names = external if callee.get("kind") == "external" else local
            key = local[event["site"]["function"]], names.get(callee.get("id"))
            sites[key] = estimate["inline_hint"], event["outcome"]
        for caller, callee, advised in [
            ("bothSite", "Hints.$get$both", True),
            ("bothSite", "Hints.$set$both", True),
            ("getterSite", "Hints.$get$getterOnly", True),
            ("getterSite", "Hints.$set$getterOnly", False),
            ("defaultSite", "Defaults.result", True),
            ("overrideSite", "OverrideUser.result", False),
            ("locallyInstantiated", "generic", True),
        ]:
            assert sites[caller, callee][0] == advised, (caller, callee)
        assert sites["hintedMixSite", "hintedMix"] == (True, "inlined-by-hint")
        assert sites["ordinaryMixSite", "ordinaryMix"] == (False, "not-profitable")
        check_call("hintedMixSite", "external", False)
        check_call("ordinaryMixSite", "external", True)
else:
    check_call("hot", "medium", debug)
    check_call("cold", "medium", debug)
    check_call("constantPath", "calculate", debug)
    check_call("unknownPath", "calculate", True)
    check_call("even", "odd", True)
    check_call("odd", "even", True)
