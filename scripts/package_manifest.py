"""Produce and merge Scoop release manifests from successfully archived components."""

import argparse
import json
import tomllib
from pathlib import Path

from target_catalog import IOS_TARGETS, host_definition

IDENTITY = ("schema", "release", "version", "revision")
SECTIONS = ("hosts", "targets", "archives")


def write(path, manifest):
    lines = []

    def table(values, prefix=()):
        if prefix:
            lines.extend(("", "[" + ".".join(json.dumps(key) for key in prefix) + "]"))
        for key, value in values.items():
            if not isinstance(value, dict):
                lines.append(f"{json.dumps(key)} = {json.dumps(value, ensure_ascii=False)}")
        for key, value in values.items():
            if isinstance(value, dict):
                table(value, (*prefix, key))

    table(manifest)
    path.parent.mkdir(parents=True, exist_ok=True)
    staged = path.with_name(path.name + ".new")
    try:
        staged.write_text("\n".join(lines) + "\n", encoding="utf-8")
        staged.replace(path)
    finally:
        staged.unlink(missing_ok=True)


def host_entry(host, release):
    info = host_definition(host)
    targets = info["distribution_targets"]
    requirements = release["targets"][info["default_target"]].copy()
    if info["system"] == "Darwin":
        requirements["minimum_os"] = release["macos_host_minimum"]
    entry = {
        "bin": "bin-" + host,
        "default-target": info["default_target"],
        "targets": targets,
        "requirements": requirements,
    }
    if ios := [name for name in targets if name in IOS_TARGETS]:
        entry["ios"] = ios
    return entry


def validate(manifest, *, local=False):
    if manifest["schema"] != 2:
        raise ValueError("Unsupported release manifest schema")
    if not manifest["hosts"]:
        raise ValueError("Missing host components")
    references = {manifest["tools"], manifest["sources"]}
    if "vendor-llvm" in manifest:
        references.add(manifest["vendor-llvm"])
    for host, selection in manifest["hosts"].items():
        if selection["default-target"] not in selection["targets"]:
            raise ValueError(f"Missing default target for {host}")
        references.add(selection["bin"])
        for target in selection["targets"]:
            if target not in manifest["targets"]:
                raise ValueError(f"Missing target {target} for {host}")
        for target in selection.get("ios", []):
            if target not in selection["targets"] or "gui" not in manifest["targets"][target]:
                raise ValueError(f"Incomplete iOS selection for {host}: {target}")
    for target, entry in manifest["targets"].items():
        if "base" not in entry:
            raise ValueError(f"Missing base for {target}")
        references.add(entry["base"])
        references.update(entry[key] for key in ("gui", "native", "profiling") if key in entry)
        if not local and (
            not entry.get("vendor-base") or bool(entry.get("gui")) != bool(entry.get("vendor-gui"))
        ):
            raise ValueError(f"Incomplete vendor selections for {target}")
        references.update(entry.get("vendor-base", []))
        references.update(entry.get("vendor-gui", []))
    if missing := references - manifest["archives"].keys():
        raise ValueError(f"Missing component archives: {', '.join(sorted(missing))}")
    return references


def merge(paths, *, local=False):
    combined = {section: {} for section in SECTIONS}
    for path in paths:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
        for key in IDENTITY:
            if key in combined and combined[key] != data[key]:
                raise ValueError(f"Release identity differs in {path}: {key}")
            combined[key] = data[key]
        for section in SECTIONS:
            for key, value in data.get(section, {}).items():
                if key in combined[section] and combined[section][key] != value:
                    raise ValueError(f"Conflicting {section}.{key} in {path}")
                combined[section][key] = value
    combined.update(tools="tools", sources="sources")
    archives = combined["archives"]
    for target, entry in combined["targets"].items():
        if (component := "lib-profiling-" + target) in archives:
            entry["profiling"] = component
    if "vendor-llvm" in archives:
        combined["vendor-llvm"] = "vendor-llvm"
    if local:
        for entry in combined["targets"].values():
            if "gui" in entry and entry["gui"] not in archives:
                del entry["gui"]
            for source_group in ("vendor-base", "vendor-gui"):
                if set(entry.get(source_group, ())).difference(archives):
                    del entry[source_group]
        for selection in combined["hosts"].values():
            selection["targets"] = [
                target for target in selection["targets"] if target in combined["targets"]
            ]
            ios = selection.pop("ios", [])
            if ios and all(
                target in selection["targets"] and "gui" in combined["targets"][target]
                for target in ios
            ):
                selection["ios"] = ios
            if selection["targets"] and selection["default-target"] not in selection["targets"]:
                selection["default-target"] = selection["targets"][0]
    references = validate(combined, local=local)
    if local:
        combined["archives"] = {key: value for key, value in archives.items() if key in references}
    elif unused := archives.keys() - references:
        raise ValueError(f"Unreferenced component archives: {', '.join(sorted(unused))}")
    return combined


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--local",
        action="store_true",
        help="Include locally available targets and optional components",
    )
    parser.add_argument(
        "--check-archives",
        action="store_true",
        help="Check files and sizes in the output directory before release",
    )
    parser.add_argument("fragments", type=Path, nargs="+")
    args = parser.parse_args()
    manifest = merge(args.fragments, local=args.local)
    if args.check_archives:
        for entry in manifest["archives"].values():
            path = args.output.parent / entry["path"]
            if path.stat().st_size != entry["size"]:
                raise ValueError(f"Incorrect size for {path}")
    write(args.output, manifest)


if __name__ == "__main__":
    main()
