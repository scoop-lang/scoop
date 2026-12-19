"""Produce and merge Scoop release manifests from successfully archived components."""

import argparse
import json
import tomllib
from pathlib import Path

from target_catalog import (
    COMPILATION_TARGETS,
    HOST_NAMES,
    IOS_TARGETS,
    host_definition,
    ordered_targets,
    release_plan,
)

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
    requirements = release["targets"][info["default_target"]].copy()
    if info["system"] == "Darwin":
        requirements["minimum_os"] = release["macos_host_minimum"]
    elif info["system"] == "Linux":
        requirements["minimum_libc"] = release["linux_host_minimum_libc"]
    return {
        "toolchain": "toolchain-" + host,
        "default-target": info["default_target"],
        "requirements": requirements,
    }


def validate(manifest):
    if manifest["schema"] != 3 or not manifest["hosts"] or not manifest["targets"]:
        raise ValueError("Expected a schema 3 release with host and target components")
    targets = manifest["targets"]
    if unknown := targets.keys() - COMPILATION_TARGETS.keys():
        raise ValueError(f"Unknown targets: {sorted(unknown)}")
    references = set()
    for host, entry in manifest["hosts"].items():
        if entry["toolchain"] != "toolchain-" + host:
            raise ValueError(f"Incorrect toolchain for {host}")
        references.add(entry["toolchain"])
    for target, entry in targets.items():
        if entry["target"] != "target-" + target:
            raise ValueError(f"Incorrect archive for {target}")
        references.add(entry["target"])
    archives = manifest["archives"]
    if references != archives.keys():
        raise ValueError(
            f"Archive list differs from component references: {sorted(references ^ archives.keys())}"
        )
    if len({archive["path"] for archive in archives.values()}) != len(archives):
        raise ValueError("Multiple components share an archive path")


def merge(paths, *, local=False, release_hosts=None):
    combined = {section: {} for section in SECTIONS}
    host_plans = {}
    producers = {}
    for path in paths:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
        for key in IDENTITY:
            if key in combined and combined[key] != data[key]:
                raise ValueError(f"Release identity differs in {path}: {key}")
            combined[key] = data[key]
        for section in SECTIONS:
            for key, value in data.get(section, {}).items():
                if key in combined[section]:
                    raise ValueError(f"Duplicate or conflicting {section}.{key} in {path}")
                combined[section][key] = value
        for target in data.get("targets", {}):
            producers[target] = data.get("producer")
        for host in data.get("hosts", {}):
            host_plans[host] = data.get("planned-targets")
    hosts, targets = combined["hosts"], combined["targets"]
    if not local:
        expected_hosts = release_hosts or list(hosts)
        if missing := hosts.keys() ^ set(expected_hosts):
            raise ValueError(f"Release host set differs from plan: {sorted(missing)}")
        plan = release_plan(expected_hosts)
        for triple, producer in plan.items():
            if triple not in targets:
                raise ValueError(f"Missing target {triple} from {producer}")
            if producers[triple] != producer:
                raise ValueError(f"Expected {triple} from {producer}, got {producers[triple]}")
        if extra := targets.keys() - plan.keys():
            raise ValueError(f"Unplanned targets: {sorted(extra)}")
    validate(combined)
    for name, host in hosts.items():
        ordered = ordered_targets(name, targets, local=local)
        if not local:
            if host["default-target"] != ordered[0]:
                raise ValueError(f"Expected default target {ordered[0]} for {name}")
            if host_plans[name] != ordered:
                raise ValueError(
                    f"Host {name} was assembled for a different target list: {host_plans[name]} (expected {ordered})"
                )
        host["default-target"] = ordered[0]
        host["targets"] = ordered
        if set(IOS_TARGETS).issubset(targets):
            host["ios"] = list(IOS_TARGETS)
        else:
            host.pop("ios", None)
    return combined


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--local",
        action="store_true",
        help="Include locally available targets",
    )
    parser.add_argument(
        "--check-archives",
        action="store_true",
        help="Check files and sizes in the output directory before release",
    )
    parser.add_argument(
        "--release-host",
        choices=HOST_NAMES,
        action="append",
        help="Required production host (repeat for all jobs)",
    )
    parser.add_argument("fragments", type=Path, nargs="+")
    args = parser.parse_args()
    if args.local == bool(args.release_host):
        parser.error("select --local or specify all --release-host jobs")
    manifest = merge(args.fragments, local=args.local, release_hosts=args.release_host)
    if not args.local or args.check_archives:
        for entry in manifest["archives"].values():
            path = args.output.parent / entry["path"]
            if path.stat().st_size != entry["size"]:
                raise ValueError(f"Incorrect size for {path}")
    write(args.output, manifest)


if __name__ == "__main__":
    main()
