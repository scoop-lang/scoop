#!/usr/bin/env python3
"""Archive one prepared release component or a target's selected vendor sources."""

import hashlib
import shutil
import tarfile
import tempfile
from pathlib import Path

import package_licenses
import package_manifest
import package_sources
import release_build
from build_llvm import VERSION
from build_support import RELEASE_CONFIG, ROOT, build_lock
from build_target import cone_groups
from library_sources import LIBRARY_VERSIONS, cone_directories, vendor_directory
from package_libraries import library_files
from prepare_gtk import NOTICE_DIRECTORY as GTK_NOTICES
from prepare_tray import NOTICE_DIRECTORY as TRAY_NOTICES
from target_catalog import (
    HMOS_TARGET,
    IOS_TARGETS,
    LINUX_GNU_TARGETS,
    PROFILING_TARGETS,
    TARGETS,
    linux_compiler_builtins,
)

TARGET_COMPONENTS = ("lib-base", "lib-gui", "lib-profiling", "native")
COMPONENTS = (
    "bin",
    "tools",
    "sources",
    *TARGET_COMPONENTS,
    "vendor-base",
    "vendor-gui",
    *package_sources.GROUPS,
)


def native_component(target):
    return target == HMOS_TARGET or TARGETS[target]["native_environment"].startswith("LlvmMingw")


def target_entry(target, has_gui, release):
    entry = {
        "base": "lib-base-" + target,
        "vendor-base": package_sources.base_vendor(target),
        "requirements": release["targets"][target],
    }
    if has_gui:
        entry.update(gui="lib-gui-" + target)
        entry["vendor-gui"] = package_sources.gui_vendor(target)
    if native_component(target):
        entry["native"] = "native-" + target
    return entry


def archive(directory, destination):
    staged = destination.with_suffix(".xz.new")
    try:
        with tarfile.open(staged, "w:xz", preset=3) as output:
            output.add(directory, arcname=".")
        staged.replace(destination)
    finally:
        staged.unlink(missing_ok=True)


def license_inputs(sysroot, target, group):
    source = ROOT / "sysroot"
    lib = sysroot / "lib" / target
    cones = cone_directories(source)
    if group == "lib-gui":
        inputs = [
            *package_licenses.skia_notices(vendor_directory(source, "skia"), target),
            *package_licenses.license_files(cones["scoop.icons.lucide"]),
        ]
        if target in LINUX_GNU_TARGETS:
            inputs.extend([lib / GTK_NOTICES, lib / TRAY_NOTICES])
        return inputs
    inputs = []
    for group in package_sources.base_vendor(target):
        for name in package_sources.BASE_GROUPS.get(group, ()):
            directory = vendor_directory(source, name)
            if name == "text_backend":
                for _, paths in package_licenses.text_license_sources(directory):
                    inputs.extend(paths)
                continue
            inputs.extend(
                package_licenses.license_files(
                    directory / "2.15" if name == "liburing" else directory
                )
            )
    if TARGETS[target]["os"] in ("linux", "windows"):
        inputs.append(lib / "unwind/share/libunwind/LICENSE.TXT")
    if linux_compiler_builtins(target):
        inputs.append(lib / "unwind/share/compiler-rt/LICENSE.TXT")
    if target in IOS_TARGETS:
        for name in ("scoop.terminal", "scoop.readline"):
            inputs.extend(package_licenses.license_files(cones[name]))
    return inputs


def copy_files(files, stage, ignore=None):
    for source, relative in files:
        dest = stage / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        if source.is_dir():
            shutil.copytree(source, dest, symlinks=True, ignore=ignore)
        else:
            shutil.copy2(source, dest)


def package(args, release, component, target=None):
    if component in ("vendor-base", "vendor-gui"):
        if component == "vendor-gui" and not cone_groups(args, target)[1]:
            raise ValueError(f"{target} provides base libraries only")
        groups = (
            package_sources.base_vendor(target)
            if component == "vendor-base"
            else package_sources.gui_vendor(target)
        )
        return [publish(args, release, group) for group in groups]
    return [publish(args, release, component, target)]


def publish(args, release, component, target=None):
    cid = component
    if component == "bin":
        cid = "bin-" + args.host
    elif component in TARGET_COMPONENTS:
        cid = component + "-" + target
    output = args.output_dir / ("scoop-" + args.version)
    state = output / ".inputs"
    state.mkdir(parents=True, exist_ok=True)
    with build_lock(state / (cid + ".lock")):
        return publish_locked(args, release, component, target, cid, output, state)


def publish_locked(args, release, component, target, cid, output, state):
    destination = output / f"scoop-{args.version}-{cid}.tar.xz"
    fragment = output / f"manifest-{cid}.toml"
    data = {
        "schema": 2,
        "release": args.version,
        "revision": args.revision,
        "version": args.version,
    }
    inputs = [
        Path(__file__),
        ROOT / "scripts/package_libraries.py",
        ROOT / "scripts/library_sources.py",
        ROOT / "scripts/package_sources.py",
        ROOT / "scripts/package_licenses.py",
        ROOT / "scripts/package_manifest.py",
        RELEASE_CONFIG,
    ]
    files, cones = [], []
    directory = None
    ignore = None
    sysroot = None
    profile_license = None
    if component == "bin":
        directory = release_build.host_work(args) / "root"
        data["hosts"] = {args.host: package_manifest.host_entry(args.host, release)}
    elif component == "tools":
        directory = args.work_dir / "tools/root"
    elif component == "sources":
        inputs.append(LIBRARY_VERSIONS)
        files = package_sources.source_files()
        ignore = package_sources.source_ignores
    elif component in package_sources.GROUPS:
        files = package_sources.vendor_files(component, args)
        if component == "vendor-llvm" and args.llvm_source:
            files.append(
                (
                    args.llvm_source / "llvm/LICENSE.TXT",
                    Path("vendor/llvm-project") / VERSION / "LICENSE.TXT",
                )
            )
    else:
        sysroot = (
            args.prepared_sysroot
            or getattr(args, "sysroot", None)
            or release_build.target_work(args, target) / "sysroot"
        )
        base, gui = cone_groups(args, target)
        if component == "native":
            if not native_component(target):
                raise ValueError(f"{target} has no separate native SDK component")
            prefix = Path("lib") / target / ("native" if target == HMOS_TARGET else "toolchain")
            files = [(sysroot / prefix, prefix)]
            if target != HMOS_TARGET:
                notice = Path("share/licenses") / cid
                files.append((sysroot / notice, notice))
        elif component == "lib-profiling":
            if target not in PROFILING_TARGETS:
                raise ValueError(f"{target} has no profiling component")
            cones = [*base, *gui]
            files = library_files(sysroot, target, component, cones)
            profile_license = (
                args.llvm_source / "compiler-rt/LICENSE.TXT"
                if args.llvm_source
                else sysroot / "lib" / target / "profiling/compiler-rt/LICENSE.TXT"
            )
            inputs.append(profile_license)
        else:
            cones = base if component == "lib-base" else gui
            if not cones:
                raise ValueError(f"{target} provides base libraries only")
            files = library_files(sysroot, target, component, cones)
            inputs += license_inputs(sysroot, target, component)
        if component == "lib-base":
            data["targets"] = {target: target_entry(target, bool(gui), release)}
    paths = [directory] if directory else [path for path, _ in files]
    current = {
        "inputs": release_build.file_inputs([*inputs, *paths], ignore),
        "fragment": data.copy(),
        "cones": cones,
    }
    record = state / (cid + ".json")
    if release_build.matches(record, current, [destination, fragment]):
        print(f"Reusing {destination.name}", flush=True)
        return fragment

    if directory:
        archive(directory, destination)
    else:
        with tempfile.TemporaryDirectory(prefix=".assemble-", dir=output) as tmp:
            stage = Path(tmp)
            copy_files(files, stage, ignore)
            if component == "sources":
                package_sources.relocate_markdown_links(stage, args.revision)
            elif component == "vendor-llvm" and not args.llvm_source:
                folder = stage / "vendor/llvm-project" / VERSION
                name = f"llvm-project-{VERSION}.src"
                with tarfile.open(folder / (name + ".tar.xz"), "r|xz") as source:
                    for member in source:
                        if member.name == name + "/llvm/LICENSE.TXT":
                            with (folder / "LICENSE.TXT").open("wb") as out:
                                shutil.copyfileobj(source.extractfile(member), out)
                            break
                    else:
                        raise ValueError(f"LLVM source archive lacks {name}/llvm/LICENSE.TXT")
            elif component == "lib-profiling":
                package_licenses.collect_profiling(stage, profile_license, target)
            elif cones:
                plan = stage / "share/scoop/install"
                plan.mkdir(parents=True)
                suffix = ".gui.list" if component == "lib-gui" else ".list"
                (plan / (target + suffix)).write_text("\n".join(cones) + "\n", encoding="utf-8")
                collect = (
                    package_licenses.collect_gui_libraries
                    if component == "lib-gui"
                    else package_licenses.collect_base_libraries
                )
                collect(stage, sysroot, target, source=ROOT / "sysroot")
            elif component == "native" and target == HMOS_TARGET:
                package_licenses.collect_hmos_native(stage, sysroot)
            archive(stage, destination)
    with destination.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    data["archives"] = {
        cid: {"path": destination.name, "size": destination.stat().st_size, "sha256": digest}
    }
    package_manifest.write(fragment, data)
    release_build.save_inputs(record, current)
    print(f"Created {destination}", flush=True)
    return fragment


def main():
    parser = release_build.parser(__doc__)
    parser.add_argument("component", choices=COMPONENTS)
    parser.add_argument("--target", choices=TARGETS)
    parser.add_argument("--prepared-sysroot", type=Path)
    parser.add_argument("--llvm-archive", type=Path)
    parser.add_argument("--llvm-source", type=Path)
    args = parser.parse_args()
    target_needed = args.component in (*TARGET_COMPONENTS, "vendor-base", "vendor-gui")
    if bool(args.target) != target_needed:
        parser.error("select --target for a per-target component only")
    release = release_build.configure(args, host_required=args.component == "bin")
    package(args, release, args.component, args.target)


if __name__ == "__main__":
    main()
