#!/usr/bin/env python3
"""Prepare one development or release sysroot using ordinary Scoop builds."""

import argparse
import base64
import graphlib
import json
import os
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

from build_support import GUI_ROOT_CONES, ROOT, SYSTEM_CONES, build_lock
from library_sources import BUNDLED_CONES, cone_directories, public_headers
from target_catalog import (
    ARMHF_TARGETS,
    COMPILATION_TARGETS,
    TARGET_FACTS,
    UNWIND_TARGETS,
    WASI_TARGETS,
    WASM_GC,
)


def host_path(carrier):
    data = base64.b64decode(carrier["bytes"], validate=True)
    if carrier["encoding"] == "UnixBytes":
        return Path(os.fsdecode(data))
    if carrier["encoding"] == "WindowsWtf16Le":
        return Path(data.decode("utf-16-le", errors="surrogatepass"))
    raise ValueError(f"unknown runtime builder path encoding: {carrier['encoding']}")


def metadata(path):
    value = path.stat()
    return [str(path), value.st_mtime_ns, value.st_size]


def save_record(path, value):
    staged = path.with_suffix(".new")
    staged.write_text(json.dumps(value, indent=2) + "\n")
    staged.replace(path)


def matches_target(condition, target):
    facts = TARGET_FACTS[target]
    matches = True
    for key, values in condition.items():
        if key not in facts:
            raise ValueError(f"unknown target predicate {key}")
        if isinstance(values, str):
            values = [values]
        if not isinstance(values, list) or any(not isinstance(v, str) for v in values):
            raise ValueError(f"target predicate {key} requires strings")
        known = {entry[key] for entry in TARGET_FACTS.values()}
        if any(value not in known for value in values):
            raise ValueError(f"unknown target predicate {key} value in {values}")
        matches = matches and facts[key] in values
    return matches


def has_target_sources(manifest, target):
    supported = manifest.get("cone", {}).get("supported-targets")
    if supported is not None and target not in supported:
        return False
    sources = manifest.get("sources")
    return not sources or any(matches_target(source.get("when", {}), target) for source in sources)


def target_dependencies(manifest, target):
    return [
        key
        for key, value in manifest.get("dependencies", {}).items()
        if not isinstance(value, dict) or matches_target(value.get("when", {}), target)
    ]


def cone_plan(sysroot, work, target):
    directories = cone_directories(sysroot)
    configured = SYSTEM_CONES.get(target, SYSTEM_CONES.get(COMPILATION_TARGETS[target]["os"]))
    names = directories if configured is None else configured
    for name in names:
        if name not in directories:
            raise ValueError(f"missing configured Cone {name} in source sysroot {sysroot}")
    manifests = [directories[name] / "Cone.toml" for name in sorted(names)]
    inputs = [metadata(path) for path in manifests]
    inputs.append(metadata(Path(__file__).resolve()))
    inputs.append({"target_facts": TARGET_FACTS, "gui_root_cones": GUI_ROOT_CONES})
    record = work / "cones.json"
    if record.exists():
        saved = json.loads(record.read_text())
        if saved.get("target") == target and saved["inputs"] == inputs:
            return saved["plan"]

    cones, dependencies = {}, {}
    for path in manifests:
        with path.open("rb") as source:
            manifest = tomllib.load(source)
        if not has_target_sources(manifest, target):
            continue
        cone = manifest["cone"]
        name = f"{cone['group']}:{cone['name']}"
        if name in cones:
            raise ValueError(f"duplicate sysroot Cone {name}")
        cones[name] = path.parent.name
        dependencies[name] = target_dependencies(manifest, target)
        if name != "scoop:scoop.core" and "scoop:scoop.core" not in dependencies[name]:
            dependencies[name].append("scoop:scoop.core")
        dependencies[name].sort()
    if not cones:
        raise ValueError(f"no Cone manifests under {sysroot / 'src'}")
    plan = {"order": [], "base": [], "gui": []}
    gui = set()
    for name in graphlib.TopologicalSorter(dependencies).static_order():
        if name not in cones:
            raise ValueError(f"sysroot dependency {name} has no source Cone")
        directory = cones[name]
        if name in GUI_ROOT_CONES or any(dependency in gui for dependency in dependencies[name]):
            gui.add(name)
        plan["order"].append(directory)
        plan["gui" if name in gui else "base"].append(directory)
    save_record(record, {"target": target, "inputs": inputs, "plan": plan})
    return plan


def cone_order(sysroot, work, target):
    return cone_plan(sysroot, work, target)["order"]


def publish_files(destination, files, record):
    """Stage known outputs before replacing a prepared directory."""
    destination = destination.resolve()
    files = list(files)
    inputs = [[metadata(source), str(relative)] for source, relative in files]
    state = {"inputs": inputs, "destination": str(destination)}
    if (
        record.exists()
        and json.loads(record.read_text()) == state
        and all((destination / relative).exists() for _, relative in files)
    ):
        print(f"Reusing {destination}", flush=True)
        return
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".prepare-", dir=destination.parent) as temporary:
        staged = Path(temporary) / "new"
        staged.mkdir()
        for source, relative in files:
            output = staged / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, output)
        previous = Path(temporary) / "previous"
        if destination.exists():
            destination.rename(previous)
        try:
            staged.rename(destination)
        except OSError:
            if previous.exists():
                previous.rename(destination)
            raise
    save_record(record, state)
    print(f"Prepared {destination}", flush=True)


def prepare_headers(runtime_root, sysroot, source_sysroot):
    state = sysroot / "lib"
    state.mkdir(parents=True, exist_ok=True)
    with build_lock(state / ".prepare-headers.lock"):
        publish_files(
            sysroot / "include",
            public_headers(runtime_root, source_sysroot),
            state / ".prepare-headers.json",
        )


def runtime(args, work, environment, native, enable_gc_stress=False, enable_startup_stats=False):
    builder = args.runtime_builder
    command = (
        [str(builder)]
        if builder
        else [
            "cargo",
            "run",
            "--quiet",
            "--release",
            "--locked",
            "--manifest-path",
            str(ROOT / "scripts/runtime_builder/Cargo.toml"),
            "--target-dir",
            environment.get("CARGO_TARGET_DIR", str(work / "rust")),
            "--",
        ]
    )
    command += [
        "--target",
        args.target,
        "--runtime-root",
        str(args.runtime_root),
        "--vendor-root",
        str(args.source_sysroot / "vendor"),
        "--cache-dir",
        str(args.cache_dir),
        *native,
    ]
    if args.profiling:
        command.extend(["--profile-runtime", str(args.profile_runtime)])
    if enable_gc_stress:
        command.append("--enable-gc-stress")
    if enable_startup_stats:
        command.append("--enable-startup-stats")
    result = subprocess.run(command, env=environment, check=True, stdout=subprocess.PIPE)
    output = json.loads(result.stdout)
    source = host_path(output["root"])
    files = [host_path(path) for path in output["files"]]
    variant = "runtime"
    if enable_gc_stress:
        variant += "-stress"
    if enable_startup_stats:
        variant += "-startup-stats"
    library_root = args.sysroot / "lib" / args.target
    if args.profiling:
        library_root /= "profiling"
    publish_files(
        library_root / variant,
        [(source / relative, relative) for relative in files],
        work / f"{variant}.json",
    )


def development_workspace(work, sources, names, library_root):
    """Select local package artifacts for the explicit development build."""
    workspace = work / "workspace"
    workspace.mkdir(parents=True, exist_ok=True)
    roots = sorted({source.parent for source in sources.values()})
    aliases = {}
    for index, root in enumerate(roots):
        alias = workspace / f"src-{index}"
        if (
            alias.is_symlink() or (os.name == "nt" and alias.exists())
        ) and alias.resolve() != root.resolve():
            if os.name == "nt":
                alias.rmdir()
            else:
                alias.unlink()
        if not alias.exists():
            if os.name == "nt":
                subprocess.run(["cmd", "/d", "/c", "mklink", "/J", alias, root], check=True)
            else:
                alias.symlink_to(root, target_is_directory=True)
        aliases[root] = alias.name
    members = [f"{aliases[sources[name].parent]}/{name}" for name in names]
    lines = ["schema = 1", "[workspace]", "members = " + json.dumps(members), "[overrides]"]
    coordinates = {}
    for name, source in sorted(sources.items()):
        with (source / "Cone.toml").open("rb") as stream:
            cone = tomllib.load(stream)["cone"]
        coordinates[name] = f"{cone['group']}:{cone['name']}"
        if name not in BUNDLED_CONES:
            coordinate = json.dumps(coordinates[name])
            path = json.dumps(str(library_root / f"{name}.slib"))
            version = json.dumps("=" + cone["version"])
            lines.append(f"{coordinate} = {{ artifact = {path}, version = {version} }}")
    manifest = workspace / "Cone.toml"
    content = "\n".join(lines) + "\n"
    if not manifest.is_file() or manifest.read_text(encoding="utf-8") != content:
        manifest.write_text(content, encoding="utf-8")
    return workspace, coordinates


def build_cones(
    sysroot,
    target,
    names,
    binaries,
    work,
    cache,
    jobs,
    environment,
    *,
    native=(),
    source_sysroot=None,
    profile="release",
    export_ir="default",
    library_root=None,
):
    library_root = library_root or sysroot / "lib" / target
    library_root.mkdir(parents=True, exist_ok=True)
    source = source_sysroot or sysroot
    bundled_only = all(name in BUNDLED_CONES for name in names)
    sources = (
        {name: source / "src" / name for name in names}
        if bundled_only
        else cone_directories(source)
    )
    if bundled_only:
        inputs = {name: [sources[name]] for name in names}
    else:
        workspace, coordinates = development_workspace(work, sources, names, library_root)
        inputs = {name: [workspace, "--package", coordinates[name]] for name in names}
    for name in names:
        print(f"Building {name} for {target}", flush=True)
        subprocess.run(
            [
                binaries[0],
                "build",
                *inputs[name],
                "--profile",
                profile,
                "--export-ir",
                export_ir,
                "--system-library-root",
                library_root,
                "--jobs",
                str(jobs),
                "--target",
                target,
                "--sysroot",
                sysroot,
                "--scoopc",
                binaries[1],
                "--cache-dir",
                cache,
                "--target-dir",
                work / "target" / name,
                "--lockfile",
                work / "locks" / f"{name}.lock",
                "-o",
                library_root / f"{name}.slib",
                *native,
            ],
            env=environment,
            check=True,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=COMPILATION_TARGETS)
    parser.add_argument("--scoop", type=Path)
    parser.add_argument("--scoopc", type=Path)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    parser.add_argument(
        "--source-sysroot", type=Path, help="Cone and vendor source root; defaults to --sysroot"
    )
    parser.add_argument(
        "--runtime-builder", type=Path, help="Use the prebuilt host runtime builder"
    )
    parser.add_argument("--part", choices=("system", "base", "gui"))
    parser.add_argument("--runtime-root", type=Path, default=ROOT / "runtime")
    parser.add_argument("--work-dir", type=Path)
    parser.add_argument("--cache-dir", type=Path)
    parser.add_argument("--cc", type=Path)
    parser.add_argument("--native-sysroot", type=Path)
    parser.add_argument("--unwind-prefix", type=Path)
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 6))
    parser.add_argument(
        "--runtime-only",
        action="store_true",
        help="Prepare runtime and public headers without building Cones",
    )
    parser.add_argument(
        "--profiling",
        action="store_true",
        help="Prepare the optional component: instrumented/full and release/full system libraries and profiling runtime",
    )
    parser.add_argument(
        "--profile-runtime",
        type=Path,
        help="Target compiler-rt profile archive from the selected LLVM toolchain; required with --profiling",
    )
    args = parser.parse_args()
    wasm = args.target == WASM_GC
    if wasm and (
        args.runtime_only
        or args.profiling
        or args.cc
        or args.unwind_prefix
        or args.native_sysroot
        or args.runtime_builder
    ):
        parser.error(
            "Wasm GC system libraries use no native runtime, toolchain or profiling inputs"
        )
    if args.target in ARMHF_TARGETS and not args.native_sysroot:
        parser.error(f"{args.target} requires --native-sysroot pointing to an armhf SDK")
    if args.target in WASI_TARGETS and not args.native_sysroot:
        args.native_sysroot = args.sysroot.resolve() / "lib" / args.target / "native/sysroot"
    if args.profiling != (args.profile_runtime is not None):
        parser.error("--profiling and --profile-runtime must be used together")
    if args.profile_runtime is not None:
        args.profile_runtime = args.profile_runtime.resolve()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if not args.runtime_only and args.scoop is None:
        parser.error("--scoop is required unless --runtime-only is used")
    args.sysroot = args.sysroot.resolve()
    args.source_sysroot = (args.source_sysroot or args.sysroot).resolve()
    args.runtime_root = args.runtime_root.resolve()
    work = (args.work_dir or ROOT / "tmp/sysroot" / args.target).resolve()
    work.mkdir(parents=True, exist_ok=True)
    args.cache_dir = (args.cache_dir or work / "cache").resolve()
    scratch = work / "scratch"
    scratch.mkdir(exist_ok=True)
    environment = dict(os.environ, TMPDIR=str(scratch), TMP=str(scratch), TEMP=str(scratch))
    if args.target in UNWIND_TARGETS and args.unwind_prefix is None:
        args.unwind_prefix = args.sysroot / "lib" / args.target / "unwind"
    native = []
    for flag, value in (
        ("--cc", args.cc),
        ("--native-sysroot", args.native_sysroot),
        ("--unwind-prefix", args.unwind_prefix),
    ):
        if value is not None:
            native.extend([flag, str(value)])

    if not wasm and args.part != "gui":
        header_source = args.source_sysroot
        # A standalone runtime build may supply only a vendor tree. Its SDK headers
        # come from the platform sources of this toolchain checkout in that case.
        if args.runtime_only and not (header_source / "src/scoop.platform").is_dir():
            header_source = ROOT / "sysroot"
        prepare_headers(args.runtime_root, args.sysroot, header_source)
    if not args.runtime_only:
        scoop = args.scoop.resolve()
        scoopc = (
            args.scoopc or scoop.with_name("scoopc.exe" if os.name == "nt" else "scoopc")
        ).resolve()
        names = (
            BUNDLED_CONES
            if args.part == "system"
            else cone_plan(args.source_sysroot, work, args.target)[args.part or "order"]
        )
        if not names:
            parser.error(f"{args.target} provides base libraries only")
        variants = (
            (("instrumented", "profiling"), ("release", "release"))
            if args.profiling
            else ((None, "release"),)
        )
        for variant, profile in variants:
            build_cones(
                args.sysroot,
                args.target,
                names,
                [scoop, scoopc],
                work / variant if variant else work,
                args.cache_dir,
                args.jobs,
                environment,
                native=native,
                source_sysroot=args.source_sysroot,
                profile=profile,
                export_ir="full" if variant else "default",
                library_root=args.sysroot / "lib" / args.target / "profiling" / variant
                if variant
                else None,
            )
    if wasm or args.part == "gui":
        return
    for enable_gc_stress in (False, True):
        for enable_startup_stats in (False, True):
            runtime(args, work, environment, native, enable_gc_stress, enable_startup_stats)
    print(
        f"Prepared {'runtime' if args.runtime_only else 'system libraries and runtime'} for {args.target}"
    )


if __name__ == "__main__":
    main()
