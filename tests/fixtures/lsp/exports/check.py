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


def query(consumer, coordinate, *args, fail=False):
    r = run(
        server,
        "query",
        "exports",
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
        fail=fail,
    )
    if fail:
        error = json.loads(r.stderr)["error"]
        assert error["code"] == "E2505", error
        return error
    response = json.loads(r.stdout)
    assert response["status"] in ("ok", "empty"), response
    result = response["result"]
    assert result["schema"] == 1 and result["target"] == target and result["provider"] == coordinate
    return response


caps = json.loads(run(server, "query", "capabilities", "--format", "json").stdout)
assert caps["result"]["capabilities"]["experimental"]["scoopExports"] == {"schema": 1}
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
assert context["name"] == "session" and not context["type"]["core"]
facade = query("glue", "test:facade:1.0.0")["result"]["items"]
assert [i["path"] for i in facade] == ["test.facade.choose"]
for f in facade[0]["candidates"]:
    assert f["declaringCone"] == provider
    assert f["id"] in {c["id"] for c in public["pick"]}
    assert [hop["name"] for hop in f["routes"][0]] == ["choose", "pick"]
assert "direct dependency" in query("glue", provider, fail=True)["message"]
assert query("facade", provider, "--name", "test.scores.secret")["status"] == "empty"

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
print("public function exports passed")
