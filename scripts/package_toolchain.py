#!/usr/bin/env python3
"""Build and package a release, or just its host or shared CI artifacts."""

import concurrent.futures
import copy
from pathlib import Path

import build_host
import build_target
import build_tools
import package_component
import package_llvm
import package_manifest
import package_sources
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


def build_package(parser, args):
    release = release_build.configure(args, host_required=args.scope != "shared")
    local = produced_targets(args.host) if args.host else []
    targets = list(dict.fromkeys(args.target or (TARGETS if args.scope == "shared" else local)))
    if args.scope == "all" and args.prepared_sysroot:
        from target_catalog import host_definition

        local = host_definition(args.host)["distribution_targets"]
    if args.scope != "shared" and (extra := set(targets) - set(local)):
        parser.error(f"{args.host} does not produce {', '.join(sorted(extra))}")
    output = args.output_dir / ("scoop-" + args.version)
    tasks = []
    fragments = []

    def submit(component, target=None):
        tasks.append(pool.submit(package_component.publish, args, release, component, target))

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        if args.scope in ("all", "shared"):
            build_tools.build(args)
            submit("tools")
            submit("sources")
            groups = {"vendor-llvm"}
            for target in targets:
                groups.update(package_sources.base_vendor(target))
                if build_target.cone_groups(args, target)[1]:
                    groups.update(package_sources.gui_vendor(target))
            args.llvm_archive = package_llvm.source_archive(args.llvm_archive, args.download_dir)
            for group in sorted(groups):
                submit(group)
        if args.scope != "shared":
            build_host.build(args, release)
            target_args = copy.copy(args)
            target_args.llvm_prefix = None
            submit("bin")
            for target in targets:
                has_gui = bool(build_target.cone_groups(args, target)[1])
                if args.prepared_sysroot is None:
                    build_target.build(target_args, target, "vendor-base")
                    build_target.build(target_args, target, "base")
                submit("lib-base", target)
                if package_component.native_component(target):
                    submit("native", target)
                if has_gui:
                    if args.prepared_sysroot is None:
                        build_target.build(target_args, target, "vendor-gui")
                        build_target.build(target_args, target, "gui")
                    submit("lib-gui", target)
                if target in PROFILING_TARGETS:
                    if args.prepared_sysroot is None:
                        build_target.build(target_args, target, "profiling")
                    elif not (args.prepared_sysroot / "lib" / target / "profiling").is_dir():
                        continue
                    submit("lib-profiling", target)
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
