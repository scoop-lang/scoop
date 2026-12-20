"""Verify the public JSON files published by scoop doc across a declaration rename."""

import json
import subprocess
import sys
from pathlib import Path

scoop, scoopc = sys.argv[1:3]
work, cache, sysroot = map(Path, sys.argv[3:6])
target = sys.argv[6]
site = work / "site"
project = work / "project"


def document(name):
    subprocess.run(
        [
            scoop,
            "doc",
            project / "consumer",
            project / "provider",
            sysroot / "src/scoop.test",
            "--sysroot",
            sysroot,
            "--scoopc",
            scoopc,
            "--target",
            target,
            "--no-deps",
            "--deny-doc-warnings",
            "--output-dir",
            site,
            "--cache-dir",
            cache,
        ],
        check=True,
        timeout=120,
    )
    index = json.loads((site / "api/index.json").read_text(encoding="utf-8"))
    assert index["schema"] == 1 and index["target"] == target
    cones = {}
    for ref in index["cones"]:
        data = json.loads((site / ref["file"]).read_text(encoding="utf-8"))
        assert data["schema"] == 1 and data["coordinate"] == ref["coordinate"]
        cones[ref["coordinate"]] = data

    provider = cones["examples.api.provider:api-provider:0.1.0"]
    [entry] = provider["declarations"]
    assert entry["name"] == name and name in entry["signature"]
    assert entry["qualifiedName"] == f"examples.api.provider.{name}"
    assert "reading text" in entry["aliases"]
    assert "α中" in entry["documentation"]["markdown"]
    source = entry["source"]
    assert source["line"] > 1 and source["byteEnd"] > source["byteStart"]
    assert (site / source["url"].split("#", 1)[0]).is_file()

    consumer = cones["examples.api.consumer:api-consumer:0.1.0"]
    assert {
        binding["name"]
        for binding in consumer["bindings"]
        if binding["reexport"]
        and binding["package"] == ["examples", "api", "consumer"]
        and binding["target"] == entry["key"]
    } == {"showReading", "show reading"}
    return cones


initial = document("describe")
signatures = [
    item["signature"]
    for item in initial["scoop:scoop.test:0.1.0"]["declarations"]
    if item["name"] == "assertEquals"
]
assert len(signatures) == 2, signatures
assert any("Equals<T>" in signature for signature in signatures), signatures
assert any("where requires" in signature for signature in signatures), signatures

for cone in ("provider", "consumer"):
    source_file = project / cone / "src/api.scoop"
    source_file.write_text(
        source_file.read_text(encoding="utf-8").replace("describe", "formatReading"),
        encoding="utf-8",
    )
document("formatReading")
print("Published API data verified.")
