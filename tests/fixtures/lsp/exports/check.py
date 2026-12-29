"""Compare public source and artifact queries from a consumer with no call site."""

import json
import subprocess
import sys
from pathlib import Path

scoop, compiler, server, pm, project, sysroot, target, cache = sys.argv[1:]
root = Path(project).resolve()
provider = "test:scores:1.0.0"


def run(*args, fail=False):
    r = subprocess.run(args, capture_output=True, text=True, cwd=root)
    assert r.returncode == int(fail), (args, r.stdout, r.stderr)
    return r


def query(consumer, coordinate, *args, fail=False, kind="exports"):
    r = run(
        server,
        "query",
        kind,
        root / consumer / "src/api.scoop",
        "--project",
        root / consumer,
        "--target",
        target,
        "--purpose",
        "production",
        "--sysroot",
        sysroot,
        "--package-manager",
        pm,
        "--package-cache-dir",
        root / "packages",
        "--format",
        "json",
        "--provider",
        coordinate,
        *args,
        fail=bool(fail),
    )
    if fail:
        error = json.loads(r.stderr)["error"]
        assert error["code"] == ("E2503" if fail == "invalid" else "E2505"), error
        return error
    response = json.loads(r.stdout)
    assert response["status"] in ("ok", "empty"), response
    result = response["result"]
    assert result["schema"] == 1 and result["target"] == target and result["provider"] == coordinate
    return response


caps = json.loads(run(server, "query", "capabilities", "--format", "json").stdout)
assert caps["result"]["capabilities"]["experimental"]["scoopExports"] == {"schema": 1}
assert caps["result"]["capabilities"]["experimental"]["scoopMembers"] == {"schema": 1}
source = query("facade", provider, "--package", "test.scores")["result"]
public = {item["path"].split(".")[-1]: item["candidates"] for item in source["items"]}
assert set(public) == {
    "add",
    "pick",
    "score",
    "maybe",
    "echo",
    "lengthPlus",
    "gather",
    "raw",
    "contextual",
} | ({"onArm"} if target.startswith("aarch64-") else set()), public.keys()
assert public["add"][0]["location"]["uri"].endswith("/scores/src/api.scoop")
assert len({f["id"] for f in public["pick"]}) == 2
assert {f["result"]["path"][0] for f in public["pick"]} == {"Int", "Long"}
assert public["add"][0]["parameters"][0]["type"] == public["add"][0]["result"]
assert public["add"][0]["parameters"][1]["calling"] == "default"
score = public["score"][0]
callback = score["parameters"][1]["type"]
assert score["suspend"] and callback["suspend"] and callback["parameters"][0]["path"] == ["String"]
assert callback["result"] == score["result"] and score["result"]["core"]
maybe = public["maybe"][0]["parameters"][1]["type"]
assert not maybe["suspend"] and maybe["result"]["path"] == ["Option"]
assert maybe["result"]["arguments"] == [score["result"]]
echo = public["echo"][0]
assert (
    echo["kind"] == "genericFunction"
    and echo["result"]["index"] == echo["typeParameters"][0]["index"] == 0
)
extension = public["lengthPlus"][0]
assert extension["owner"]["kind"] == "extension" and extension["receiver"]["path"] == ["String"]
assert public["gather"][0]["parameters"][0]["elementType"] == score["result"]
assert public["raw"][0]["safety"] == "unsafe"
context = public["contextual"][0]["contextParameters"][0]
assert context["name"] == "session"
assert context["type"]["core"] and context["type"]["path"] == ["Context"]
assert not context["type"]["arguments"][0]["core"]
facade = query("glue", "test:facade:1.0.0")["result"]["items"]
assert [i["path"] for i in facade] == ["test.facade.choose", "test.facade.setup"]
for f in facade[0]["candidates"]:
    assert f["declaringCone"] == provider
    assert f["id"] in {c["id"] for c in public["pick"]}
    assert [hop["name"] for hop in f["routes"][0]] == ["choose", "pick"]
assert "direct dependency" in query("glue", provider, fail=True)["message"]
assert query("facade", provider, "--name", "test.scores.secret")["status"] == "empty"


def members(consumer, *args, coordinate=provider, fail=False):
    return query(consumer, coordinate, *args, fail=fail, kind="members")


def named(consumer, *names):
    return members(consumer, *[arg for name in names for arg in ("--name", name)])["result"][
        "items"
    ]


def models(consumer):
    response = members(consumer, "--package", "test.model")
    assert response["status"] == "ok"
    result = {i["path"].split(".")[-1]: i["candidates"][0] for i in response["result"]["items"]}
    assert set(result) == {
        "Base",
        "NamedReader",
        "Reader",
        "Pair",
        "Event",
        "Level",
        "Numbers",
        "Options",
    }
    return result


def method(owner, name):
    [match] = [m for m in owner["methods"] if m["name"] == name]
    return match


def semantic(value):
    if isinstance(value, dict):
        return {k: semantic(v) for k, v in value.items() if k not in {"documentation", "location"}}
    if isinstance(value, list):
        return [semantic(i) for i in value]
    return value


model = models("facade")
options = model["Options"]
assert options["documentation"] == "Options for a request."
assert options["annotations"][0]["arguments"][1]["value"]["value"] is True
assert not options["constructors"] and not options["fields"]
props = {p["name"]: p for p in options["properties"]}
assert set(props) == {"selected", "original", "count"}
assert (
    props["selected"]["writable"] and props["selected"]["type"] == options["type"]["arguments"][0]
)
assert props["selected"]["documentation"] == "The last value."
assert props["original"]["inherited"] and props["original"]["owner"] == model["Base"]["declaration"]
assert (
    props["count"]["readable"]
    and not props["count"]["writable"]
    and props["count"]["setter"] is None
)
assert not ({"reset", "restricted"} & {m["name"] for m in options["methods"]})
assert len({m["id"] for m in options["methods"] if m["name"] == "selected"}) == 2
assert not method(options, "read")["inherited"]
assert method(model["NamedReader"], "read")["inherited"]
assert (
    method(options, "resolve")["suspend"]
    and method(options, "resolve")["parameters"][0]["type"]["suspend"]
)
assert method(options, "apply")["parameters"][0]["calling"] == "default"
assert method(options, "apply")["parameters"][0]["type"]["receiver"] == model["Pair"]["type"]
assert method(options, "apply")["annotations"][0]["arguments"][0]["value"]["value"] == "apply"
assert method(options, "map")["result"]["index"] == 1
assert model["Pair"]["constructors"][0]["parameters"][1]["calling"] == "default"
assert [f["name"] for f in model["Pair"]["fields"]] == ["left", "right"]
variants = model["Event"]["variants"]
assert [v["style"] for v in variants] == ["unit", "positional", "constructor"]
assert [f["name"] for f in variants[2]["fields"]] == ["value", "count"]
assert variants[2]["fields"][0]["type"] == model["Event"]["type"]["arguments"][0]
assert model["Level"]["integralType"] == "Int16"
assert [v["value"] for v in model["Level"]["variants"]] == ["-3", "64"]
nums = model["Numbers"]
assert nums["alias"]["kind"] == "typeAlias" and nums["declaration"] == options["declaration"]
instantiated = method(nums, "map")
assert instantiated["result"]["index"] == 0 and instantiated["result"]["name"] == "R"
assert instantiated["parameters"][0]["type"]["parameters"][0]["arguments"] == [score["result"]]
assert method(nums, "inherited")["result"] == method(nums, "read")["result"]
items = named(
    "facade",
    "test.model.Hidden",
    "test.model.Secret",
    "test.model.Pair.Factory",
    "test.scores.TestOnly",
    "test.scores.Arm",
    "test.model.Missing",
)
assert [len(i["candidates"]) for i in items] == [0, 0, 1, 0, int(target.startswith("aarch64-")), 0]
facade_id = "test:facade:1.0.0"
receiver = facade[1]["candidates"][0]["parameters"][0]["type"]["receiver"]
assert receiver == nums["type"]
batch = members(
    "glue",
    "--name",
    "test.facade.Settings",
    "--type",
    json.dumps(receiver),
    "--type",
    json.dumps(model["Pair"]["companion"]),
    "--type",
    json.dumps(model["Event"]["type"]),
    coordinate=facade_id,
)["result"]["items"]
reexport = batch[0]["candidates"][0]
assert reexport["declaration"] == options["declaration"] and reexport["declaringCone"] == provider
assert [hop["name"] for hop in reexport["routes"][0]] == ["Settings", "Options"]
assert batch[1]["candidates"][0]["type"] == receiver
assert method(batch[2]["candidates"][0], "make")["result"] == model["Pair"]["type"]
assert not batch[3]["candidates"]  # Unrelated transitive declaration, even with its ID.
assert "direct dependency" in members("glue", fail=True)["message"]
typed_id = "genericType:" + options["declaration"]["id"]
filtered = members("facade", "--type", typed_id, "--member", "selected")["result"]["items"][0][
    "candidates"
][0]
assert len(filtered["properties"]) == 1 and len(filtered["methods"]) == 2
assert members("facade", "--type", "type:" + "0" * 64)["status"] == "empty"
assert (
    "arguments"
    in members("facade", "--type", json.dumps(dict(receiver, arguments=[])), fail="invalid")[
        "message"
    ]
)
assert "hexadecimal" in members("facade", "--type", "type:bad", fail="invalid")["message"]


assert props["selected"]["getter"]["annotations"][0]["arguments"][0]["value"]["value"] == "Read"
assert method(nums, "accept")["parameters"][0]["elementType"] == score["result"]
assert model["Pair"]["nestedTypes"][0]["declaration"] == model["Pair"]["companion"]["declaration"]
assert model["Event"]["constructors"][2]["name"] == "Tagged"
assert model["Event"]["constructors"][2]["parameters"][1]["calling"] == "default"
ptr = members("facade", "--name", "Ptr", coordinate="scoop:scoop.core:0.1.0")["result"]["items"][0][
    "candidates"
][0]
loads = [m for m in ptr["methods"] if m["name"] == "load"]
assert {len(m["parameters"]) for m in loads} == {0, 1}
assert all(m["releaseCallability"]["requiredTypes"] == [ptr["type"]["pointee"]] for m in loads)
assert method(ptr, "cast")["releaseCallability"]["requiredTypes"][0]["index"] == 1


def extensions(consumer):
    c = members(consumer, "--type", json.dumps(receiver), "--include-extensions")["result"][
        "items"
    ][0]["candidates"][0]
    ext = {e["path"]: e for e in c["extensions"]}
    assert set(ext) == {"test.model.extra", "test.model.optionValue"}
    assert (
        ext["test.model.extra"]["type"] == score["result"]
        and not ext["test.model.extra"]["writable"]
    )
    assert ext["test.model.optionValue"]["kind"] == "genericFunction"
    return ext


source_extensions = extensions("facade")
open_event = dict(
    model["Event"]["type"], arguments=[{"kind": "parameter", "index": 3, "name": "Item"}]
)
event_req = members(
    "facade", "--type", json.dumps(open_event), "--type", json.dumps(options["declaration"])
)["result"]["items"]
event = event_req[0]["candidates"][0]
assert event["typeParameters"][0]["inputIndex"] == 3
assert event["variants"][1]["fields"][0]["type"] == {
    "kind": "parameter",
    "name": "Item",
    "index": 0,
}
assert event_req[1]["candidates"][0]["type"] == options["type"]
nested = dict(model["Event"]["type"], arguments=[callback])
nested_result = members("facade", "--type", json.dumps(nested))["result"]["items"][0]["candidates"][
    0
]
assert nested_result["variants"][1]["fields"][0]["type"] == callback

build = run(
    scoop,
    "--package-manager",
    pm,
    "build",
    "scores",
    "--release",
    "--emit-slib",
    "--scoopc",
    compiler,
    "--target",
    target,
    "--sysroot",
    sysroot,
    "--cache-dir",
    cache,
    "--package-cache",
    root / "packages",
    "--message-format",
    "json",
)
rows = [json.loads(line) for line in build.stderr.splitlines() if line.startswith("{")]
artifact = next(
    Path(r["output"]).resolve() for r in rows if r.get("output", "").endswith("scores.slib")
)
consumer = root / "artifact"
(consumer / "src").mkdir(parents=True)
(consumer / "src/api.scoop").write_text("package test.artifact\n")
manifest = (
    (root / "glue/Cone.toml")
    .read_text()
    .replace('"glue"', '"artifact"')
    .replace("test:facade", "test:scores")
    .replace('path = "../facade"', f'artifact = "{artifact.as_posix()}"')
)
(consumer / "Cone.toml").write_text(manifest)
error = query("artifact", provider, fail=True)
invalid = error["diagnostics"][0]
assert invalid["uri"].endswith("/artifact/Cone.toml")
diagnostic = invalid["diagnostics"][0]
assert diagnostic["code"] == "E2014" and diagnostic["range"]["start"]["line"] > 0
(consumer / "Cone.toml").write_text(manifest.replace('{ version = "1.0.0"', '{ version = "=1.0.0"'))
names = ["score", "missing", "pick", "secret", "hidden", "score"]
items = query(
    "artifact", provider, *[arg for name in names for arg in ("--name", "test.scores." + name)]
)["result"]["items"]
assert [i["path"] for i in items] == ["test.scores." + name for name in names]
assert [len(i["candidates"]) for i in items] == [1, 0, 2, 0, 0, 1]
assert items[0] == items[-1]
assert items[0]["candidates"] == [dict(score, location=None)]
binary = models("artifact")
assert semantic(extensions("artifact")) == semantic(source_extensions)
assert semantic(binary) == semantic(model)
assert binary["Options"]["documentation"] is None and binary["Options"]["location"] is None
queried = members("artifact", "--type", json.dumps(receiver))["result"]["items"][0]["candidates"][0]
assert semantic(queried) == semantic(batch[1]["candidates"][0])
print("public function and member exports passed")
