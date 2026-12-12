#!/usr/bin/env python3
"""Build and stage the native tools for the current release host."""

import copy
import json
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

import build_external_command
import build_lldb
import build_llvm
import package_debugger
import package_licenses
import package_llvm
import package_native
import package_windows
import release_build
from build_scoop_example import example_sources, stage_examples
from build_support import ROOT, apple_architecture, build_lock, source_metadata
from build_tools import extension_name
from library_sources import BASE, CORE_CONES, UI, public_headers
from target_catalog import (
    HOST_NAMES,
    host_definition,
    native_target_for_host,
    ordered_targets,
    produced_targets,
    release_plan,
)

TOOLS = (
    "scoop",
    "scoopc",
    "scoop-link",
    "scoop-lsp",
    "scoop-pm",
    "scoop-codec-generator",
    "scoop-cli-generator",
    "scoop-db-generator",
)


def stage_binaries(root, binaries, host_system):
    (root / "bin").mkdir(parents=True, exist_ok=True)
    for binary in binaries:
        name = "sco.exe" if host_system == "Windows" and binary.name == "scoop.exe" else binary.name
        shutil.copy2(binary, root / "bin" / name)


def assemble_llvm(root, args, host_system, python):
    """Stage selected LLVM tools and the debugger in the host command component."""
    native = package_llvm.stage(root, args.llvm_prefix, host_system)
    debugger, version, license_file, search = package_debugger.stage(
        root,
        args.llvm_prefix,
        args.debugger_prefix,
        args.debugger_python,
        args.host,
        args.python_license,
        windows_compiler=args.mingw_ucrt / "bin/clang.exe" if host_system == "Windows" else None,
        paths=python,
    )
    native.update(debugger)
    return native, version, license_file, search


def assemble_bin(root, args, release, python_version, native):
    """Stage the host command package, installation manifest and shared documents."""
    sysroot = ROOT / "sysroot"
    host_system = host_definition(args.host)["system"]
    (root / "VERSION").write_text(
        f"{args.version}\nrevision: {args.revision}\nhost: {args.host}\n", encoding="utf-8"
    )
    share = root / "share/scoop"
    share.mkdir(parents=True, exist_ok=True)
    for name in ("README.md", "RELEASE-NOTES.md"):
        shutil.copy2(ROOT / "scripts/distribution" / name, share / name)
    installer = "post-install.ps1" if host_system == "Windows" else "post-install.sh"
    shutil.copy2(ROOT / "scripts/distribution" / installer, root / installer)
    if installer.endswith(".sh"):
        (root / installer).chmod(0o755)
    for source, relative in public_headers(ROOT / "runtime", sysroot):
        destination = share / "include" / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination)
    stage_examples(root)
    package_licenses.collect_bin(root, ROOT, args.host)
    metadata = {"python_version": python_version, "libraries": sorted(path.name for path in native)}
    write_target_metadata(root, args, release, **metadata)
    return metadata


def write_target_metadata(root, args, release, python_version, libraries):
    share = root / "share/scoop"
    targets = args.release_targets
    default_target = targets[0]
    plan = share / "install"
    plan.mkdir(exist_ok=True)
    cone_manifests = [
        tomllib.loads((ROOT / "sysroot/src" / name / "Cone.toml").read_text(encoding="utf-8"))
        for name in CORE_CONES
    ]
    manifest = [
        "schema = 1",
        f"version = {json.dumps(args.version)}",
        f"source_revision = {json.dumps(args.revision)}",
        f"host = {json.dumps(args.host)}",
        f"default_target = {json.dumps(default_target)}",
        f"vscode_extension = {json.dumps('tooling/' + extension_name())}",
        'programming_skill = "tooling/scoop-programming"',
        f"llvm = {json.dumps(release['llvm'])}",
        f"lldb = {json.dumps(release['llvm'])}",
        f"debugger_python = {json.dumps(python_version)}",
        'debugger_formatters = "share/scoop/debugger/scoop_lldb.py"',
        f"host_libraries = {json.dumps(libraries)}",
    ]
    if host_definition(args.host)["system"] == "Windows":
        manifest.append(f"llvm_mingw = {json.dumps(release['llvm_mingw'])}")
    for target in targets:
        manifest += ["", f"[targets.{target}]"]
        manifest += [
            f"{key} = {json.dumps(value)}" for key, value in release["targets"][target].items()
        ]
        manifest.append(f"cones = {json.dumps(CORE_CONES)}")
    for cone_manifest in cone_manifests:
        cone = cone_manifest["cone"]
        manifest += [
            "",
            "[[cones]]",
            f"coordinate = {json.dumps(':'.join(cone[key] for key in ('group', 'name', 'version')))}",
        ]
    for path, lines in ((plan / "targets.list", targets), (share / "toolchain.toml", manifest)):
        staged = path.with_suffix(".new")
        staged.write_text("\n".join(lines) + "\n", encoding="utf-8")
        staged.replace(path)


def select_targets(args, local_targets):
    if args.release_host:
        if args.host not in args.release_host:
            raise ValueError(f"Release plan omits build host {args.host}")
        return ordered_targets(args.host, release_plan(args.release_host))
    return ordered_targets(args.host, local_targets, local=True)


def arguments(parser):
    parser.add_argument(
        "--release-host",
        action="append",
        choices=HOST_NAMES,
        help="One producer in the full release plan (repeat for every participating host)",
    )
    parser.add_argument("--llvm-source", type=Path)
    parser.add_argument("--llvm-archive", type=Path)
    parser.add_argument("--llvm-prefix", type=Path)
    parser.add_argument("--debugger-prefix", type=Path)
    parser.add_argument("--debugger-python", default=sys.executable)
    parser.add_argument("--python-license", type=Path)


def llvm_source_work(work, llvm_prefix):
    # Incremental CMake builds keep the source path from the original work directory.
    return work if llvm_prefix is not None else (work / "llvm").resolve().parent


def standalone_commands(system):
    names = ["scoop-example", "scoop-bundle", "scoop-hmos"]
    if system == "Darwin":
        names.append("scoop-ios")
    return names


def host_inputs(args, work, release, python, examples):
    llvm = args.llvm_prefix or work / "llvm/installed"
    debugger = args.debugger_prefix or work / "lldb/installed"
    source_work = llvm_source_work(work, args.llvm_prefix)
    upstream = args.llvm_source or source_work / "inputs" / f"llvm-project-{build_llvm.VERSION}.src"
    paths = [
        ROOT / "Cargo.toml",
        ROOT / "Cargo.lock",
        ROOT / "compiler",
        ROOT / "scripts/runtime_builder",
        ROOT / "tooling/scoop-pgo",
        *(
            ROOT / "tooling" / name
            for name in standalone_commands(host_definition(args.host)["system"])
        ),
        ROOT / "tooling/vscode-scoop/debugger",
        ROOT / "tooling/vscode-scoop/package.json",
        ROOT / "scripts/distribution",
        ROOT / "scripts/build_scoop_example.py",
        ROOT / "scripts/patches",
        ROOT / "scripts/release.toml",
        ROOT / "scripts/windows_debugger_launcher.c",
        ROOT / "sysroot/share/scoop/examples",
        *(ROOT / "sysroot" / name for name in examples),
        *(src for src, _ in public_headers(ROOT / "runtime", ROOT / "sysroot")),
        ROOT / "sysroot/vendor/ryu/README.scoop.md",
        ROOT / "sysroot/vendor/llvm-project" / build_llvm.VERSION / "patches",
        *(ROOT / "sysroot/src" / name / "Cone.toml" for name in CORE_CONES),
        *package_licenses.license_files(ROOT),
        *package_licenses.license_files(BASE),
        *package_licenses.license_files(UI),
    ]
    for name in (
        "build_host",
        "build_external_command",
        "build_llvm",
        "build_lldb",
        "build_support",
        "library_sources",
        "package_llvm",
        "package_native",
        "package_debugger",
        "package_debugger_windows",
        "package_licenses",
        "package_windows",
        "build_tools",
        "release_build",
        "target_catalog",
    ):
        paths.append(ROOT / "scripts" / (name + ".py"))
    if args.mingw_ucrt:
        paths.extend(
            args.mingw_ucrt / name for name in ("bin", "include", "x86_64-w64-mingw32/lib")
        )
    for path in [
        llvm / "bin",
        llvm / "lib",
        debugger,
        args.python_license,
        args.llvm_archive,
        Path(args.debugger_python),
        ROOT / ".cargo",
        upstream / "llvm/LICENSE.TXT",
        upstream / "libunwind/include",
        upstream / "libunwind/LICENSE.TXT",
    ]:
        if path and path.exists():
            paths.append(path)
    # Native builders patch the selected source tree during their first build.
    upstream_inputs = []
    if upstream.is_dir():
        if not args.llvm_prefix:
            upstream_inputs.extend(source_metadata(upstream, build_llvm.SOURCE_PARTS))
        if not args.debugger_prefix:
            upstream_inputs.extend(build_lldb.source_inputs(upstream))
    archive = args.download_dir / f"llvm-project-{build_llvm.VERSION}.src.tar.xz"
    if not args.llvm_source and not args.llvm_archive and archive.is_file():
        paths.append(archive)
    python_files = []
    if python:
        prefix = Path(python["prefix"])
        python_files = [Path(python["executable"]), Path(python["stdlib"])]
        python_files.extend(path for path in (prefix / "Python", prefix / "DLLs") if path.exists())
        python_files.extend(sorted(prefix.glob("python*.dll")))
        python_files.extend(sorted(Path(python["libdir"]).glob("libpython*.so*")))
    ignore = shutil.ignore_patterns("target", "tests", "__pycache__", "*.pyc", ".DS_Store")
    return {
        "host": args.host,
        "version": args.version,
        "revision": args.revision,
        "release": release,
        "python": str(args.debugger_python),
        "python-files": release_build.file_inputs(
            python_files,
            shutil.ignore_patterns(
                "site-packages",
                "dist-packages",
                "__pycache__",
                "test",
                "tests",
                "idlelib",
                "tkinter",
                "turtledemo",
                "ensurepip",
                "config-*",
                "_tkinter*",
                "*.pyc",
            ),
        ),
        "llvm": str(llvm),
        "debugger": str(debugger),
        "upstream": upstream_inputs,
        "files": release_build.file_inputs(paths, ignore),
        "environment": {
            key: os.environ.get(key)
            for key in (
                "PATH",
                "RUSTUP_TOOLCHAIN",
                "RUSTC",
                "RUSTC_WRAPPER",
                "CARGO_BUILD_TARGET",
                "CARGO_TARGET_DIR",
                "CC",
                "CXX",
                "SDKROOT",
                "DEVELOPER_DIR",
                "LIB",
                "INCLUDE",
            )
        },
    }


def build(args, release):
    work = release_build.host_work(args)
    work.mkdir(parents=True, exist_ok=True)
    state = work / "stage.json"
    with build_lock(work / "build.lock"):
        if state.is_file():
            previous = json.loads(state.read_text(encoding="utf-8"))
            if previous.get("inputs") == host_inputs(
                args, work, release, previous.get("python"), previous.get("examples", ())
            ) and all((work / path).exists() for path in previous["outputs"]):
                if previous["targets"] != args.release_targets:
                    write_target_metadata(work / "root", args, release, **previous["metadata"])
                    previous["targets"] = args.release_targets
                    release_build.save_inputs(state, previous)
                print(f"Reusing host {args.host}", flush=True)
                return work / "root"
        python = package_debugger.python_paths(args.debugger_python)
        dest, metadata = build_locked(copy.copy(args), release, work, python)
        examples = [path.relative_to(ROOT / "sysroot").as_posix() for path in example_sources()]
        outputs = [str(path.relative_to(work)) for path in dest.rglob("*") if path.is_file()]
        outputs.append("scoop-runtime-builder" + (".exe" if os.name == "nt" else ""))
        release_build.save_inputs(
            state,
            {
                "inputs": host_inputs(args, work, release, python, examples),
                "examples": examples,
                "outputs": outputs,
                "metadata": metadata,
                "targets": args.release_targets,
                "python": python,
            },
        )
        return dest


def build_locked(args, release, work, python):
    host = host_definition(args.host)
    host_system = host["system"]
    windows = host_system == "Windows"
    if windows and not args.mingw_ucrt:
        raise ValueError("the Windows host build requires --mingw-ucrt")
    scratch = work / "scratch"
    scratch.mkdir(parents=True, exist_ok=True)
    environment = dict(
        os.environ,
        TMPDIR=str(scratch),
        TMP=str(scratch),
        TEMP=str(scratch),
        SCOOP_RELEASE_VERSION=args.version,
        SCOOP_SOURCE_REVISION=args.revision,
        CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", str(work / "cargo")),
    )
    if host_system == "Darwin":
        environment["MACOSX_DEPLOYMENT_TARGET"] = release["macos_host_minimum"]
    if windows:
        package_windows.host_environment(args, environment)
    if args.llvm_source is None:
        args.llvm_source, _ = package_llvm.prepare(
            llvm_source_work(work, args.llvm_prefix), None, args.llvm_archive, args.download_dir
        )
    else:
        args.llvm_source = args.llvm_source.resolve(strict=True)
    if args.llvm_prefix is None:
        args.llvm_prefix = work / "llvm/installed"
        release_build.script(
            "build_llvm.py",
            [
                "--source",
                args.llvm_source,
                "--build-dir",
                work / "llvm",
                "--prefix",
                args.llvm_prefix,
                "--jobs",
                args.jobs,
                *(
                    [
                        "--cc",
                        args.mingw_ucrt / "bin/clang.exe",
                        "--cxx",
                        args.mingw_ucrt / "bin/clang++.exe",
                    ]
                    if windows
                    else []
                ),
            ],
            environment,
        )
    args.llvm_prefix = args.llvm_prefix.resolve()
    suffix = ".exe" if windows else ""
    if windows:
        environment["PATH"] = str(args.llvm_prefix / "bin") + os.pathsep + environment["PATH"]
    actual_llvm = subprocess.check_output(
        [str(args.llvm_prefix / "bin" / ("llvm-config" + suffix)), "--version"],
        text=True,
        env=environment,
    ).strip()
    if actual_llvm != release["llvm"]:
        raise ValueError(f"release requires LLVM {release['llvm']}, found {actual_llvm}")
    if args.debugger_prefix is None:
        args.debugger_prefix = work / "lldb/installed"
        release_build.script(
            "build_lldb.py",
            [
                "--source",
                args.llvm_source,
                "--llvm-prefix",
                args.llvm_prefix,
                "--build-dir",
                work / "lldb",
                "--prefix",
                args.debugger_prefix,
                "--python",
                args.debugger_python,
                *(
                    [
                        "--cc",
                        args.mingw_ucrt / "bin/clang.exe",
                        "--cxx",
                        args.mingw_ucrt / "bin/clang++.exe",
                    ]
                    if windows
                    else []
                ),
                "--jobs",
                args.jobs,
            ],
            environment,
        )
    args.debugger_prefix = args.debugger_prefix.resolve()
    environment["LLVM_SYS_221_PREFIX"] = str(args.llvm_prefix)
    flags = []
    if windows:
        host_target, _ = native_target_for_host(args.host)
        flags = [
            "-C",
            "target-cpu=" + release["targets"][host_target]["cpu"],
        ]
    else:
        flags = ["-C", f"link-arg=-Wl,-rpath,{args.llvm_prefix / 'lib'}"]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "-p",
            "scoop",
            "-p",
            "scoopc",
            "-p",
            "scoop-linker",
            "-p",
            "scoop-generators",
            "-p",
            "scoop-lsp",
            "-p",
            "scoop-pm",
            "-p",
            "scoop-api",
            "-p",
            "scoop-pgo",
            "--bins",
            "-j",
            str(args.jobs),
        ],
        cwd=ROOT,
        env=environment,
        check=True,
    )
    cargo_output = Path(environment["CARGO_TARGET_DIR"]).resolve()
    if windows:
        cargo_output /= args.host
    binaries = [cargo_output / "release" / (name + suffix) for name in TOOLS]
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "--manifest-path",
            ROOT / "scripts/runtime_builder/Cargo.toml",
            "-j",
            str(args.jobs),
        ],
        cwd=ROOT,
        env=environment,
        check=True,
    )
    builder = cargo_output / "release" / ("scoop-runtime-builder" + suffix)
    helper = work / builder.name
    command_env = environment.copy()
    command_env.pop("CARGO_ENCODED_RUSTFLAGS", None)
    commands = [cargo_output / "release" / (name + suffix) for name in ("scoop-api", "scoop-pgo")]
    for name in standalone_commands(host_system):
        commands.append(
            build_external_command.build(name, Path(environment["CARGO_TARGET_DIR"]), command_env)
        )
    destination = work / "root"
    with release_build.stage_directory(destination) as bin_root:
        stage_binaries(bin_root, binaries, host_system)
        debugger_files, python_version, python_license, debugger_search = assemble_llvm(
            bin_root, args, host_system, python
        )
        for command in commands:
            debugger_files[command.resolve()] = build_external_command.install(command, bin_root)
        if host_system != "Darwin":
            package_llvm.stage_unwind_headers(bin_root, args.llvm_source)
        if host_system == "Windows":
            native = package_native.windows(
                bin_root,
                bin_root,
                binaries,
                args.llvm_prefix / "bin",
                debugger_files,
                search_directories=debugger_search,
            )
        elif host_system == "Darwin":
            native = package_native.darwin(
                bin_root,
                bin_root,
                binaries,
                args.llvm_prefix / "lib",
                debugger_files,
                architecture=apple_architecture(host["arch"]),
            )
        else:
            native = package_native.linux(
                bin_root,
                bin_root,
                binaries,
                args.llvm_prefix / "lib",
                debugger_files,
                search_directories=debugger_search,
            )
        package_licenses.collect_llvm(bin_root, args.llvm_source, args.host, native, python_license)
        metadata = assemble_bin(bin_root, args, release, python_version, native)
        if windows:
            package_llvm.share_windows_aliases(bin_root, package_debugger.LLVM_TOOLS)
    shutil.copy2(builder, helper)
    return destination, metadata


def main():
    parser = release_build.parser(__doc__)
    arguments(parser)
    package_windows.arguments(parser)
    args = parser.parse_args()
    release = release_build.configure(args, host_required=True)
    args.release_targets = select_targets(args, produced_targets(args.host))
    build(args, release)


if __name__ == "__main__":
    main()
