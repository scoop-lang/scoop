"""Stage tools with the candidate base libraries in an isolated local registry."""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import tomli_w
from build_support import ROOT
from target_catalog import current_host

BASE = ROOT / "sysroot/libraries/base"


def stage_registry(driver, host, mingw=()):
    # Use the pinned base checkout's release recipes, including its choice of
    # compatible prebuilt vendor headers and archives for PCRE2.
    sys.path.insert(0, str(BASE / "scripts/registry"))
    from previous_inputs import download, extract, restore_inputs
    from release import plan, read_manifest, stage

    if not os.environ.get("SCOOP_HOME"):
        raise ValueError("Set SCOOP_HOME to a separate test directory")

    def publish(root):
        # A source package without an explicit dependency registry consults
        # the consumer's sysroot and defaults, even after a local publish.
        manifest = read_manifest(root)
        for dep, info in manifest.get("dependencies", {}).items():
            if dep != "scoop:scoop.core":
                if isinstance(info, str):
                    info = manifest["dependencies"][dep] = {"version": info}
                info["registry"] = "local"
        (root / "Cone.toml").write_text(tomli_w.dumps(manifest), encoding="utf-8")
        subprocess.run(
            [driver, "pm", "publish", root, "--registry", "local", "--offline"], check=True
        )

    libraries = ["std", "json", "platform"]
    tools = [
        "scoop.generator",
        "scoop-codec-generator",
        "scoop-cli-generator",
        "scoop-db-generator",
    ]
    if mingw:
        libraries.append("regex")
    versions = {}
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory).resolve()
        project = work / "base"
        ignore = shutil.ignore_patterns("target", "Cone.lock", ".scoop")
        for part in [*libraries, "test-runtime"]:
            subdir = "src/test-runtime" if part == "test-runtime" else "src/scoop." + part
            shutil.copytree(BASE / subdir, project / subdir, ignore=ignore)
        for file in ("LICENSE-MIT", "LICENSE-APACHE"):
            shutil.copyfile(BASE / file, project / file)
        if mingw:
            shutil.copytree(
                BASE / "vendor/pcre2",
                project / "vendor/pcre2",
                ignore=shutil.ignore_patterns("*.tar.*"),
            )
        (project / "Cone.toml").write_text(
            'schema = 1\n[workspace]\nmembers = []\n[registry]\ndefault = "local"\n'
        )
        for part in libraries:
            name = "scoop." + part
            versions[part] = read_manifest(BASE / "src" / name)["cone"]["version"]
            data = plan(BASE, ROOT, f"scoop/{name}/v{versions[part]}")
            if data["targets"] is not None:
                data["targets"] = mingw if part == "regex" else [host]
                data["facts"] = {t: data["facts"][t] for t in data["targets"]}
            if data["previous"]:
                restore_inputs(data, work / "native")
            stage(project, data, work / "native")
            publish(project / data["path"])

        # Keep the published tools' source and dependency version constraints.
        # Only redirect external dependencies to the staged registry.
        for name in tools:
            index = json.loads(download(f"packages/scoop/{name}.json"))
            record = next(
                v for v in index["versions"] if v["version"] == "0.1.0" and not v.get("yanked")
            )
            root = work / name
            extract(record, root)
            (root / "package.tar.zst").unlink()
            publish(root)
    return versions


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scoop", required=True, type=Path)
    args = parser.parse_args()
    stage_registry(args.scoop.resolve(), current_host()["default_target"])
