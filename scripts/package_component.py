#!/usr/bin/env python3
"""Archive a prepared host toolchain or target runtime and core libraries."""

import hashlib
import shutil
import tarfile
import tempfile
from pathlib import Path

import package_licenses
import package_manifest
import release_build
from build_support import RELEASE_CONFIG, ROOT, build_lock
from package_libraries import library_files
from target_catalog import (
    ANDROID_TARGET,
    COMPILATION_TARGETS,
    HMOS_TARGET,
    PROFILING_TARGETS,
    TARGETS,
    UNWIND_TARGETS,
    WASI_TARGETS,
    WASM_GC,
    linux_compiler_builtins,
)

COMPONENTS = ("toolchain", "target")


def archive(directory, destination):
    staged = destination.with_suffix(".xz.new")
    try:
        with tarfile.open(staged, "w:xz", preset=3) as output:
            output.add(directory, arcname=".")
        staged.replace(destination)
    finally:
        staged.unlink(missing_ok=True)


def target_licenses(sysroot, target):
    lib = sysroot / "lib" / target
    source = ROOT / "sysroot/vendor"
    notices = sysroot / "share/licenses" / f"target-{target}"

    def llvm(component, directory):
        # A distributed target keeps these files with its notices, outside lib/.
        built = lib / directory / "LICENSE.TXT"
        packaged = notices / component / "LICENSE.TXT"
        return component, [packaged if packaged.is_file() else built]

    yield "ryu", package_licenses.license_files(source / "ryu")
    if target == WASM_GC:
        return
    if TARGETS[target]["os"] != "windows" and TARGETS[target]["exception_model"] != "Explicit":
        yield "libbacktrace", package_licenses.license_files(source / "libbacktrace")
    if target == ANDROID_TARGET:
        yield "Android-NDK", [lib / "native/NOTICE", lib / "native/NOTICE.toolchain"]
    if target in WASI_TARGETS:
        yield llvm("compiler-rt", "native/compiler-rt")
        directory = notices / "wasi-libc"
        if not directory.is_dir():
            directory = lib / "native/wasi-libc"
        yield "wasi-libc", package_licenses.license_files(directory)
    if target in UNWIND_TARGETS:
        yield llvm("libunwind", "unwind/share/libunwind")
    if linux_compiler_builtins(target):
        yield llvm("compiler-builtins", "unwind/share/compiler-rt")
    if target in PROFILING_TARGETS:
        yield llvm("compiler-rt-profile", "profiling/compiler-rt")


def copy_files(files, stage):
    for source, relative in files:
        dest = stage / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        if source.is_dir():
            shutil.copytree(source, dest, symlinks=True)
        else:
            shutil.copy2(source, dest)


def publish(args, release, component, target=None, sysroot=None, docs=None):
    cid = component
    if component == "toolchain":
        cid += "-" + args.host
    elif component == "target":
        cid += "-" + target
    output = args.output_dir / ("scoop-" + args.version)
    state = output / ".inputs"
    state.mkdir(parents=True, exist_ok=True)
    with build_lock(state / (cid + ".lock")):
        return publish_locked(args, release, component, target, cid, output, state, sysroot, docs)


def publish_locked(args, release, component, target, cid, output, state, sysroot, docs):
    destination = output / f"scoop-{args.version}-{cid}.tar.xz"
    fragment = output / f"manifest-{cid}.toml"
    data = {
        "schema": 3,
        "release": args.version,
        "revision": args.revision,
        "version": args.version,
    }
    inputs = [
        Path(__file__),
        ROOT / "scripts/package_libraries.py",
        ROOT / "scripts/library_sources.py",
        ROOT / "scripts/package_licenses.py",
        ROOT / "scripts/package_manifest.py",
        RELEASE_CONFIG,
    ]
    files = []
    licenses = []
    directory = None
    if component == "toolchain":
        directory = release_build.host_work(args) / "root"
        data["hosts"] = {args.host: package_manifest.host_entry(args.host, release)}
        data["planned-targets"] = args.release_targets
    else:
        sysroot = sysroot or release_build.target_work(args, target) / "sysroot"
        files = library_files(sysroot, target)
        site = Path("docs") / target
        files.append((docs or sysroot / site, site))
        if target in TARGETS and TARGETS[target]["native_environment"].startswith("LlvmMingw"):
            inputs.append(sysroot / "lib" / target / "toolchain/include/windows.h")
            notices = Path("share/licenses") / ("native-" + target)
            files.append((sysroot / notices, notices))
        licenses = list(target_licenses(sysroot, target))
        inputs.extend(path for _, paths in licenses for path in paths)
        if args.host:
            data["producer"] = args.host
        data["targets"] = {target: {"target": cid, "requirements": release["targets"][target]}}
    paths = [directory] if directory else [path for path, _ in files]
    current = {"inputs": release_build.file_inputs([*inputs, *paths]), "fragment": data.copy()}
    record = state / (cid + ".json")
    if release_build.matches(record, current, [destination, fragment]):
        print(f"Reusing {destination.name}", flush=True)
        return fragment

    if directory:
        archive(directory, destination)
    else:
        with tempfile.TemporaryDirectory(prefix=".assemble-", dir=output) as tmp:
            stage = Path(tmp)
            copy_files(files, stage)
            collector = package_licenses.Collector(stage / "share/licenses" / cid)
            for name, paths in licenses:
                collector.add(name, "See included documents", paths)
            collector.finish()
            if target == HMOS_TARGET:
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
    parser.add_argument("--target", choices=COMPILATION_TARGETS)
    parser.add_argument("--prepared-sysroot", type=Path)
    args = parser.parse_args()
    target_needed = args.component == "target"
    if bool(args.target) != target_needed:
        parser.error("select --target for a per-target component only")
    release = release_build.configure(args, host_required=args.component == "toolchain")
    if args.component == "toolchain":
        plan = release_build.host_work(args) / "root/share/scoop/install/targets.list"
        args.release_targets = plan.read_text(encoding="utf-8").splitlines()
    publish(args, release, args.component, args.target, args.prepared_sysroot)


if __name__ == "__main__":
    main()
