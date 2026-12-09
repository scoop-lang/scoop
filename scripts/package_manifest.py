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
        "toolchain": "toolchain-" + host,
        "default-target": info["default_target"],
        "targets": targets,
        "requirements": requirements,
    }
    if ios := [name for name in targets if name in IOS_TARGETS]:
        entry["ios"] = ios
    return entry


def validate(manifest):
    if manifest["schema"] != 3 or not manifest["hosts"]:
        raise ValueError("Expected a schema 3 release with host components")
    references = {manifest["tooling"]}
    targets = set()
    for host, entry in manifest["hosts"].items():
        if entry["default-target"] not in entry["targets"]:
            raise ValueError(f"Missing default target for {host}")
        if set(entry.get("ios", ())) - set(entry["targets"]):
            raise ValueError(f"Incomplete iOS selection for {host}")
        references.add(entry["toolchain"])
        targets.update(entry["targets"])
    if targets != manifest["targets"].keys():
        raise ValueError(
            f"Target list differs from the available target packages: {targets ^ manifest['targets'].keys()}"
        )
    references.update(entry["target"] for entry in manifest["targets"].values())
    if references != manifest["archives"].keys():
        raise ValueError(
            f"Archive list differs from the component references: {references ^ manifest['archives'].keys()}"
        )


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
    combined["tooling"] = "tooling"
    if local:
        for host in combined["hosts"].values():
            host["targets"] = [
                target for target in host["targets"] if target in combined["targets"]
            ]
            if host.get("ios") and not set(host["ios"]).issubset(host["targets"]):
                del host["ios"]
            if host["targets"] and host["default-target"] not in host["targets"]:
                host["default-target"] = host["targets"][0]
    validate(combined)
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
