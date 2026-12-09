#!/usr/bin/env python3
"""Build and stage the native tools for the current release host."""

import copy
import json
import os
import re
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
from build_skia import DISTRIBUTION_TARGETS as SKIA_TARGETS
from build_support import ROOT, build_lock, source_metadata
from build_tools import extension_name
from compression_backends import PACKAGES as COMPRESSION_PACKAGES
from library_sources import BASE, cone_directories
from prepare_sysroot import cone_plan
from target_catalog import host_definition, native_target_for_host

TOOLS = (
    "scoop",
    "scoopc",
    "scoop-link",
    "scoop-lsp",
    "scoop-pm",
    "scoop-codec-generator",
    "scoop-cli-generator",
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


def assemble_bin(root, targets, args, release, orders, python_version, native):
    """Stage the host command package, installation manifest and shared documents."""
    sysroot = ROOT / "sysroot"
    host_system = host_definition(args.host)["system"]
    (root / "VERSION").write_text(
        f"{args.version}\nrevision: {args.revision}\nhost: {args.host}\n", encoding="utf-8"
    )
    cone_manifests = [
        tomllib.loads((path / "Cone.toml").read_text(encoding="utf-8"))
        for path in sorted(cone_directories(sysroot).values())
    ]
    share = root / "share/scoop"
    share.mkdir(parents=True, exist_ok=True)
    for name in ("README.md", "RELEASE-NOTES.md"):
        shutil.copy2(ROOT / "scripts/distribution" / name, share / name)
    installer = "post-install.ps1" if host_system == "Windows" else "post-install.sh"
    shutil.copy2(ROOT / "scripts/distribution" / installer, root / installer)
    if installer.endswith(".sh"):
        (root / installer).chmod(0o755)
    plan = share / "install"
    plan.mkdir()
    default_target = host_definition(args.host)["default_target"]
    ordered_targets = [default_target, *(target for target in targets if target != default_target)]
    (plan / "targets.list").write_text("\n".join(ordered_targets) + "\n", encoding="utf-8")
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
        f"openssl = {json.dumps(release['openssl'])}",
        f"pcre2 = {json.dumps(release['pcre2'])}",
        f"host_libraries = {json.dumps(sorted(path.name for path in native))}",
    ]
    if host_system == "Windows":
        manifest.append(f"llvm_mingw = {json.dumps(release['llvm_mingw'])}")
    if any(target in SKIA_TARGETS for target in targets):
        manifest.append(f"skia = {json.dumps(release['skia'])}")
    manifest += [
        f"{name} = {json.dumps(release[name])}"
        for name in ("encoding_standard", "punycode_source", "icu4x", "unicode", "unicode-width")
    ]
    manifest += [
        f"{package['name']} = {json.dumps(release[package['name']])}"
        for package in COMPRESSION_PACKAGES
    ]
    uring = (BASE / "vendor/liburing/2.15/liburing.spec").read_text(encoding="utf-8")
    uring_version = re.search(r"^Version:\s+(\S+)", uring, re.MULTILINE)[1]
    manifest += [
        f"liburing = {json.dumps(uring_version)}",
        "ryu_revision = "
        + json.dumps(
            re.search(
                r"固定 commit：`([0-9a-f]+)`",
                (sysroot / "vendor/ryu/README.scoop.md").read_text(encoding="utf-8"),
            )[1]
        ),
    ]
    for target in targets:
        manifest += ["", f"[targets.{target}]"]
        manifest += [
            f"{key} = {json.dumps(value)}" for key, value in release["targets"][target].items()
        ]
        base_cones, gui_cones = orders[target]["base"], orders[target]["gui"]
        manifest.append(f"cones = {json.dumps(base_cones)}")
        manifest.append(f"gui_cones = {json.dumps(gui_cones)}")
    for cone_manifest in cone_manifests:
        cone = cone_manifest["cone"]
        manifest += [
            "",
            "[[cones]]",
            f"coordinate = {json.dumps(':'.join(cone[key] for key in ('group', 'name', 'version')))}",
        ]
    (share / "toolchain.toml").write_text("\n".join(manifest) + "\n", encoding="utf-8")
    package_licenses.collect_bin(root, ROOT, args.host)


def arguments(parser):
    parser.add_argument("--llvm-source", type=Path)
    parser.add_argument("--llvm-archive", type=Path)
    parser.add_argument("--llvm-prefix", type=Path)
    parser.add_argument("--debugger-prefix", type=Path)
    parser.add_argument("--debugger-python", default=sys.executable)
    parser.add_argument("--python-license", type=Path)


def llvm_source_work(work, llvm_prefix):
    # Incremental CMake builds keep the source path from the original work directory.
    return work if llvm_prefix is not None else (work / "llvm").resolve().parent


def host_inputs(args, work, release, python):
    llvm = args.llvm_prefix or work / "llvm/installed"
    debugger = args.debugger_prefix or work / "lldb/installed"
    source_work = llvm_source_work(work, args.llvm_prefix)
    upstream = args.llvm_source or source_work / "inputs" / f"llvm-project-{build_llvm.VERSION}.src"
    tools = ["scoop-bundle", "scoop-example", "scoop-hmos"]
    if host_definition(args.host)["system"] == "Darwin":
        tools.append("scoop-ios")
    paths = [
        ROOT / "Cargo.toml",
        ROOT / "Cargo.lock",
        ROOT / "compiler",
        ROOT / "scripts/runtime_builder",
        *(ROOT / "tooling" / name for name in tools),
        ROOT / "tooling/vscode-scoop/debugger",
        ROOT / "tooling/vscode-scoop/package.json",
        ROOT / "scripts/distribution",
        ROOT / "scripts/patches",
        ROOT / "scripts/release.toml",
        ROOT / "scripts/windows_debugger_launcher.c",
        BASE / "vendor/liburing/2.15/liburing.spec",
        ROOT / "sysroot/vendor/ryu/README.scoop.md",
        ROOT / "sysroot/vendor/llvm-project" / build_llvm.VERSION / "patches",
        *(path / "Cone.toml" for path in sorted(cone_directories().values())),
        *package_licenses.license_files(ROOT),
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
        "prepare_sysroot",
        "release_build",
        "target_catalog",
    ):
        paths.append(ROOT / "scripts" / (name + ".py"))
    for prefix in (args.mingw_msvcrt, args.mingw_ucrt):
        if prefix:
            paths.extend([prefix / "include", prefix / "LICENSE.TXT", prefix / "bin"])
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
    extra_commands = ROOT / "sysroot/commands"
    built = {"scoop-example", "scoop-bundle", "scoop-api", "scoop-pgo", "scoop-hmos", "scoop-ios"}
    paths.extend(
        path
        for path in sorted(extra_commands.iterdir())
        if path.name != ".gitkeep" and path.stem not in built
    )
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
                args, work, release, previous.get("python")
            ) and all((work / path).exists() for path in previous["outputs"]):
                print(f"Reusing host {args.host}", flush=True)
                return work / "root"
        python = package_debugger.python_paths(args.debugger_python)
        dest = build_locked(copy.copy(args), release, work, python)
        outputs = [str(path.relative_to(work)) for path in dest.rglob("*") if path.is_file()]
        outputs.append("scoop-runtime-builder" + (".exe" if os.name == "nt" else ""))
        release_build.save_inputs(
            state,
            {
                "inputs": host_inputs(args, work, release, python),
                "outputs": outputs,
                "python": python,
            },
        )
        return dest


def build_locked(args, release, work, python):
    host_system = host_definition(args.host)["system"]
    windows = host_system == "Windows"
    if windows and (not args.mingw_ucrt or not args.mingw_msvcrt):
        raise ValueError("the Windows host build requires --mingw-ucrt and --mingw-msvcrt")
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
    names = ["scoop-example", "scoop-bundle", "scoop-hmos"]
    if host_system == "Darwin":
        names.append("scoop-ios")
    for name in names:
        commands.append(
            build_external_command.build(name, Path(environment["CARGO_TARGET_DIR"]), command_env)
        )
    targets = host_definition(args.host)["distribution_targets"]
    orders = {}
    for target in targets:
        selection = work / "cones" / target
        selection.mkdir(parents=True, exist_ok=True)
        orders[target] = cone_plan(ROOT / "sysroot", selection, target)
    destination = work / "root"
    with release_build.stage_directory(destination) as bin_root:
        stage_binaries(bin_root, binaries, host_system)
        debugger_files, python_version, python_license, debugger_search = assemble_llvm(
            bin_root, args, host_system, python
        )
        ignored = [".gitkeep"]
        for name in (
            "scoop-example",
            "scoop-bundle",
            "scoop-api",
            "scoop-pgo",
            "scoop-hmos",
            "scoop-ios",
        ):
            ignored.extend([name, name + ".exe"])
        shutil.copytree(
            ROOT / "sysroot/commands",
            bin_root / "commands",
            ignore=shutil.ignore_patterns(*ignored),
        )
        for command in commands:
            dest = bin_root / "commands" / command.name
            shutil.copy2(command, dest)
            debugger_files[command.resolve()] = dest
        if host_system != "Darwin":
            package_llvm.stage_unwind_headers(bin_root, args.llvm_source)
        if windows:
            package_windows.stage_shared_headers(bin_root, args)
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
                bin_root, bin_root, binaries, args.llvm_prefix / "lib", debugger_files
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
        assemble_bin(bin_root, targets, args, release, orders, python_version, native)
        if windows:
            package_llvm.share_windows_aliases(bin_root, package_debugger.LLVM_TOOLS)
    shutil.copy2(builder, helper)
    return destination


def main():
    parser = release_build.parser(__doc__)
    arguments(parser)
    package_windows.arguments(parser)
    args = parser.parse_args()
    release = release_build.configure(args, host_required=True)
    build(args, release)


if __name__ == "__main__":
    main()
