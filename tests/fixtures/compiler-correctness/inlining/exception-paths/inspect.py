"""Inspect actual callers, retaining unknown effects and enclosing handlers."""

import json
import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
source = path.read_text()
release = sys.argv[2] == "release"
functions = list(re.finditer(r"^  fun (\S+) @fn(\d+).*?(?=^  fun |\Z)", source, re.M | re.S))


def body(name):
    return next(function.group() for function in functions if function[1] == name)


def calls_use(function):
    targets = re.findall(r"^      call (?:[^\n]* = )?@fn(\d+) direct", function, re.M)
    return any(f[2] in targets and f[1].startswith("$extension.use") for f in functions)


for name in ("usingLease", "directLease"):
    function = body(name)
    if release:
        for token in ("ClassAlloc", "ClosureAlloc", "ClosureCapture", "      call ", "landing_pad"):
            assert token not in function, (name, token)
    elif name == "usingLease":
        assert "ClosureAlloc" in function and calls_use(function), name

for name in ("guardedUse", "guardedDirect"):
    function = body(name)
    assert "landing_pad" in function and "throw " in function, name
    if release:
        for token in ("ClassAlloc", "ClosureAlloc", "ClosureCapture"):
            assert token not in function, (name, token)
        calls = re.findall(r"^      call (.*)$", function, re.M)
        assert calls and all(call.endswith("@scoop_rt_prepare_throwable direct") for call in calls)
    elif name == "guardedUse":
        assert "ClosureAlloc" in function and calls_use(function), name

if release:
    protected = body("protectedLoop")
    assert "ClosureAlloc" not in protected and "ClosureCapture" not in protected
    assert "forward_exception" in protected
    imported = body("importedGuarded")
    assert "landing_pad" not in imported and "      call " not in imported
    cleanup = body("cleanupFailure")
    assert not calls_use(cleanup)
    assert "ClassAlloc" not in cleanup and "ClosureAlloc" not in cleanup
    retained = body("retainedReference")
    assert "ClosureAlloc" not in retained and not calls_use(retained)
    factory = next(function for function in functions if function[1] == "escapingPayload")
    assert "ClassAlloc Payload" in factory.group()
    assert f"= @fn{factory[2]} direct" in retained and "global_assign retained" in retained
    assert "landing_pad" in body("cleanupFailure")
    assert "ClosureAlloc" in body("bodyFailure") and calls_use(body("bodyFailure"))
    assert calls_use(body("unresolved"))
    assert "      call " not in body("externalCleanup")
    report = json.loads(path.with_name("optimizations.json").read_text())

    def external_estimates(caller, callee):
        local = next(f["id"] for f in report["functions"] if f["name"] == caller)
        external = next(f["id"] for f in report["external_callables"] if f["name"] == callee)
        return [
            event
            for event in report["events"]
            if event["pass"] == "inline"
            and event["site"]["function"] == local
            and event["target"].get("callee") == {"kind": "external", "id": external}
            and event["estimate"] is not None
        ]

    for caller, callee, copies in (
        ("gated", "ifPositive", 1),
        ("twoArms", "selectArm", 2),
        ("normalCallback", "withHandler", 1),
        ("throwingCallback", "withHandler", 1),
    ):
        event = next(
            e for e in external_estimates(caller, callee) if e["outcome"] == "inlined-callback-pair"
        )
        estimate = event["estimate"]
        pair = estimate["callback_pair"]
        assert (
            pair["invokes"] == copies
            and pair["cost"]["growth"] <= estimate["caller_remaining_growth"]
        )
        assert pair["region_growth"] <= estimate["region_remaining_growth"]
        assert "ClosureAlloc" not in body(caller) and "ClosureCapture" not in body(caller), caller
        if caller == "throwingCallback":
            assert estimate["ordinary"]["growth"] > estimate["region_remaining_growth"]
            assert "landing_pad" in body(caller)
    forwarded = external_estimates("passCallback", "withHandler")
    assert forwarded and all(e["estimate"]["callback_pair"] is None for e in forwarded)
    # The returned object is the only live root at both collections; eliminated
    # closure locals must not turn into extra roots merely because they remain declared.
    retained_id = next(
        int(function[2]) for function in functions if function[1] == "retainedReference"
    )
    lowered = re.split(r"(?=^  fun )", path.with_name("lir.txt").read_text(), flags=re.M)[1:][
        retained_id
    ]
    payload = re.search(r"^    local %(\d+) payload: ptr<managed>$", lowered, re.M)[1]
    collections = [
        line for line in lowered.splitlines() if "runtime @scoop_rt_gc_collect()" in line
    ]
    assert len(collections) == 2
    assert all(f"live=[local{payload}:ptr<managed>@0]" in line for line in collections)
