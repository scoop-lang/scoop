#!/usr/bin/env python3
"""Build and package a release, or just its host or shared CI artifacts."""

import concurrent.futures
import copy
from pathlib import Path

import build_host
import build_target
import build_tools
import package_component
import package_manifest
import package_windows
import release_build
from target_catalog import PROFILING_TARGETS, TARGETS, produced_targets


def argument_parser(description=__doc__, *, include_version=True):
    parser = release_build.parser(description, version=include_version)
    build_host.arguments(parser)
    build_target.arguments(parser)
    package_windows.arguments(parser)
    parser.add_argument("--vscode-extension", type=Path)
    parser.add_argument("--prepared-sysroot", type=Path)
    parser.add_argument("--scope", choices=("all", "shared", "host"), default="all")
    parser.add_argument(
        "--target",
        action="append",
        choices=TARGETS,
        help="Select a local production target (repeatable)",
    )
    return parser


def selected_targets(parser, args):
    produced = produced_targets(args.host)
    targets = list(dict.fromkeys(args.target or produced))
    allowed = TARGETS if args.scope == "all" and args.prepared_sysroot else produced
    if extra := set(targets) - set(allowed):
        parser.error(
            f"{args.host} does not produce {', '.join(sorted(extra))}. "
            "Use --scope all --prepared-sysroot with all selected target resources."
        )
    return targets


def build_package(parser, args):
    release = release_build.configure(args, host_required=args.scope != "shared")
    if args.release_host and args.scope != "host":
        parser.error("--release-host is for --scope host. Local packages use the selected targets.")
    targets = []
    if args.scope != "shared":
        targets = selected_targets(parser, args)
        args.release_targets = build_host.select_targets(args, targets)
    output = args.output_dir / ("scoop-" + args.version)
    tasks = []

    def submit(component, target=None, sysroot=None, docs=None):
        tasks.append(
            pool.submit(package_component.publish, args, release, component, target, sysroot, docs)
        )

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        if args.scope in ("all", "shared"):
            build_tools.build(args)
            submit("tooling")
        if args.scope != "shared":
            build_host.build(args, release)
            target_args = copy.copy(args)
            target_args.llvm_prefix = None
            submit("toolchain")
            for target in targets:
                docs = None
                sysroot = args.prepared_sysroot
                if sysroot is None:
                    build_target.build(target_args, target, "target-native")
                    sysroot = build_target.build(target_args, target, "system")
                    if target in PROFILING_TARGETS:
                        build_target.build(target_args, target, "profiling")
                else:
                    docs = release_build.target_work(args, target) / "docs"
                    build_target.document(target_args, target, sysroot, docs)
                submit("target", target, sysroot, docs)
        fragments = [task.result() for task in tasks]

    label = "shared" if args.scope == "shared" else args.host
    listing = output / f"packages-{label}.list"
    assets = []
    for fragment in fragments:
        component = fragment.stem.removeprefix("manifest-")
        assets.extend([f"scoop-{args.version}-{component}.tar.xz", fragment.name])
    staged = listing.with_suffix(".new")
    staged.write_text("\n".join(assets) + "\n", encoding="utf-8")
    staged.replace(listing)
    if args.scope == "all":
        manifest = output / "manifest.toml"
        package_manifest.write(manifest, package_manifest.merge(fragments, local=True))
        return manifest
    return listing


def main():
    parser = argument_parser()
    build_package(parser, parser.parse_args())


if __name__ == "__main__":
    main()
