#!/usr/bin/env python3
"""Prepare one target's native inputs, base libraries or GUI libraries."""

import os
import shutil
import subprocess
import tomllib
from pathlib import Path

import package_llvm
import package_windows
import prepare_hmos
import release_build
from build_support import RELEASE_CONFIG, ROOT, build_lock
from library_sources import CORE_CONES
from prepare_sysroot import cone_plan
from target_catalog import HMOS_TARGET, LINUX_GNU_TARGETS, PROFILING_TARGETS, TARGETS

PARTS = ("target-native", "system", "vendor-base", "base", "vendor-gui", "gui", "profiling")


def arguments(parser, *, development=False):
    parser.add_argument("--sysroot", type=Path, help="Destination development sysroot")
    parser.add_argument("--gnu-cc")
    parser.add_argument("--musl-cc", default="musl-gcc")
    parser.add_argument("--unwind-cc", default="clang")
    parser.add_argument("--unwind-cxx", default="clang++")
    parser.add_argument("--musl-include", type=Path)
    if development:
        parser.add_argument("--gn", default="gn")
        parser.add_argument("--gtk-prefix", type=Path, default=Path("/usr"))
        parser.add_argument("--tray-prefix", type=Path, default=Path("/usr"))
    parser.add_argument(
        "--hmos-native-sdk", type=Path, default=os.environ.get("SCOOP_HMOS_NATIVE_SDK") or None
    )


def cone_groups(args, target):
    work = release_build.target_work(args, target) / "cones"
    work.mkdir(parents=True, exist_ok=True)
    source = ROOT / "sysroot"
    with build_lock(work / "cones.lock"):
        plan = cone_plan(source, work, target)
        return plan["base"], plan["gui"]


def build(args, target, part):
    work = release_build.target_work(args, target)
    work.mkdir(parents=True, exist_ok=True)
    sysroot = (args.sysroot or work / "sysroot").resolve()
    lib = sysroot / "lib" / target
    lib.mkdir(parents=True, exist_ok=True)
    with build_lock(lib / ".prepare-target.lock"):
        prepare(args, target, part, work, sysroot)
        if part == "system":
            document(args, target, sysroot, sysroot / "docs" / target)
    return sysroot


def prepare(args, target, part, work, sysroot):
    if part == "profiling" and target not in PROFILING_TARGETS:
        raise ValueError(f"{target} has no profiling component")
    if part in ("gui", "vendor-gui") and not cone_groups(args, target)[1]:
        raise ValueError(f"{target} provides base libraries only")
    host = release_build.host_work(args)
    root = host / "root"
    lib = sysroot / "lib" / target
    facts = TARGETS[target]
    env = os.environ.copy()
    if facts["os"] in ("darwin", "ios"):
        variable = (
            "MACOSX_DEPLOYMENT_TARGET" if facts["os"] == "darwin" else "IPHONEOS_DEPLOYMENT_TARGET"
        )
        with RELEASE_CONFIG.open("rb") as source:
            env[variable] = tomllib.load(source)["targets"][target]["minimum_os"]
    env["PATH"] = str(root / "bin") + os.pathsep + env.get("PATH", "")
    llvm = args.llvm_prefix or root / "libexec/llvm"
    native = []
    cc = None
    sdk = None
    if target == HMOS_TARGET:
        cc = llvm / "bin" / ("clang.exe" if os.name == "nt" else "clang")
        sdk = lib / "native/sysroot"
        if part in ("target-native", "vendor-base") and args.hmos_native_sdk:
            sdk = prepare_hmos.stage_native_sdk(args.hmos_native_sdk, lib / "native")
        if not sdk.is_dir():
            raise ValueError(f"{target} requires --hmos-native-sdk or prepared {sdk}")
    elif facts["os"] == "linux":
        cc = args.musl_cc if facts["env"] == "musl" else args.gnu_cc or llvm / "bin/clang"
    elif facts["os"] == "windows":
        if facts["native_environment"].startswith("LlvmMingw"):
            sdk = package_windows.mingw_prefix(args, target)
            saved_sdk = work / "mingw-prefix.txt"
            if sdk is None and saved_sdk.is_file():
                sdk = Path(saved_sdk.read_text(encoding="utf-8"))
            if sdk is None:
                raise ValueError(f"{target} requires its --mingw-msvcrt or --mingw-ucrt prefix")
            sdk = sdk.resolve(strict=True)
            cc = sdk / "bin/clang.exe"
        else:
            cc = llvm / "bin/clang-cl.exe"
    if cc:
        native += ["--cc", cc]
    if sdk:
        native += ["--native-sysroot", sdk]
    common = ["--target", target, "--jobs", args.jobs]

    def dependency(script, name, prefix, options):
        release_build.script(
            script, [*common, "--build-dir", work / name, "--prefix", prefix, *options], env
        )

    compiler = ["--cc", cc] if cc else []
    if part == "vendor-base":
        flags = native if target == HMOS_TARGET else compiler
        openssl = (
            package_windows.openssl_arguments(args, target) if facts["os"] == "windows" else []
        )
        for script, name, prefix, options in (
            ("build_openssl.py", "openssl", lib / "openssl", [*flags, *openssl]),
            ("build_compression.py", "compression", lib, flags),
            ("build_pcre2.py", "pcre2", lib, flags),
        ):
            dependency(script, name, prefix, options)
    if part in ("target-native", "vendor-base"):
        if facts["os"] in ("linux", "windows"):
            source = args.llvm_source
            if source is None:
                host.mkdir(parents=True, exist_ok=True)
                with build_lock(host / "build.lock"):
                    source, _ = package_llvm.prepare(
                        host, None, args.llvm_archive, args.download_dir
                    )
            options = ["--source", source]
            if facts["os"] == "windows":
                dependency(
                    "build_windows_unwind.py", "unwind", lib / "unwind", [*options, *compiler]
                )
                if sdk:
                    package_windows.stage_target_sdk(sysroot, target, args, prefix=sdk)
                    if not saved_sdk.is_file() or saved_sdk.read_text(encoding="utf-8") != str(sdk):
                        staged = saved_sdk.with_suffix(".new")
                        staged.write_text(str(sdk), encoding="utf-8")
                        staged.replace(saved_sdk)
            else:
                options += ["--cc", args.unwind_cc, "--cxx", args.unwind_cxx]
                if facts["env"] == "musl":
                    if not args.musl_include:
                        raise ValueError(f"{target} requires --musl-include for the unwind build")
                    options += ["--musl-include", args.musl_include]
                dependency("build_llvm_unwind.py", "unwind", lib / "unwind", options)
        return

    if part == "vendor-gui":
        flags = native if target == HMOS_TARGET else (["--cc", cc] if cc else [])
        if target in LINUX_GNU_TARGETS:
            flags = ["--cc", llvm / "bin/clang"]
        dependency("build_skia.py", "skia", lib, [*flags, "--gn", args.gn])
        if target in LINUX_GNU_TARGETS:
            for name, prefix in (("gtk", args.gtk_prefix), ("tray", args.tray_prefix)):
                release_build.script(
                    f"prepare_{name}.py",
                    [
                        "--target",
                        target,
                        "--prefix",
                        lib,
                        "--development-prefix",
                        prefix,
                        "--build-dir",
                        work / name,
                    ],
                    env,
                )
        return

    suffix = ".exe" if os.name == "nt" else ""
    driver = root / "bin" / ("sco.exe" if os.name == "nt" else "scoop")
    if not driver.is_file():
        raise FileNotFoundError(f"{target} {part} requires the host driver at {driver}")
    if part == "gui" and not (lib / "scoop.core.slib").is_file():
        raise FileNotFoundError(f"{target} gui requires the base libraries at {lib}")
    if facts["os"] in ("windows", "linux"):
        native += ["--unwind-prefix", lib / "unwind"]
    if part == "profiling":
        source = args.llvm_source
        if source is None:
            with build_lock(host / "build.lock"):
                source, _ = package_llvm.prepare(host, None, args.llvm_archive, args.download_dir)
        profile_dir = work / "profile-runtime"
        archive = profile_dir / "profile.a"
        profile_cc = args.unwind_cc if facts["os"] == "linux" else cc or llvm / "bin/clang"
        flags = ["--cc", profile_cc]
        if facts["env"] == "musl":
            flags += ["--musl-include", args.musl_include]
        release_build.script(
            "build_profile_runtime.py",
            [*common, "--source", source, "--build-dir", profile_dir, "--output", archive, *flags],
            env,
        )
        options = ["--part", "system", "--profiling", "--profile-runtime", archive]
        notice = lib / "profiling/compiler-rt"
        notice.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / "compiler-rt/LICENSE.TXT", notice)
    else:
        options = ["--part", part]
    release_build.script(
        "prepare_sysroot.py",
        [
            *common,
            *options,
            "--sysroot",
            sysroot,
            "--source-sysroot",
            ROOT / "sysroot",
            "--scoop",
            driver,
            "--runtime-builder",
            host / ("scoop-runtime-builder" + suffix),
            "--work-dir",
            work / ("profiling" if part == "profiling" else "cones"),
            "--cache-dir",
            work / "cache",
            *native,
        ],
        env,
    )


def document(args, target, sysroot, destination):
    work = release_build.target_work(args, target)
    host = release_build.host_work(args) / "root/bin"
    driver = host / ("sco.exe" if os.name == "nt" else "scoop")
    cones = [ROOT / "sysroot/src" / name for name in CORE_CONES]
    suffix = driver.suffix
    inputs = [
        Path(__file__),
        driver,
        host / ("scoopc" + suffix),
        host / ("scoop-pm" + suffix),
        host.parent / "VERSION",
        *cones,
        *(sysroot / "lib" / target / (name + ".slib") for name in CORE_CONES),
    ]
    work.mkdir(parents=True, exist_ok=True)
    record = work / "documentation.json"
    with build_lock(work / "document.lock"):
        current = {
            "inputs": release_build.file_inputs(
                inputs, lambda path, _: ("target",) if path in cones else ()
            ),
            "destination": str(destination),
        }
        if release_build.matches(
            record, current, [destination / "index.html", destination / "api/index.json"]
        ):
            return
        env = dict(os.environ, PATH=str(host) + os.pathsep + os.environ.get("PATH", ""))
        subprocess.run(
            [
                driver,
                "doc",
                *(cone / "Cone.toml" for cone in cones),
                "--target",
                target,
                "--sysroot",
                sysroot,
                "--jobs",
                str(args.jobs),
                "--no-deps",
                "--deny-doc-warnings",
                "--cache-dir",
                work / "cache",
                "--target-dir",
                work / "doc-build",
                "--output-dir",
                destination,
            ],
            check=True,
            env=env,
        )
        release_build.save_inputs(record, current)


def main():
    parser = release_build.parser(__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--part", required=True, choices=PARTS)
    parser.add_argument("--llvm-source", type=Path)
    parser.add_argument("--llvm-archive", type=Path)
    parser.add_argument("--llvm-prefix", type=Path)
    package_windows.arguments(parser, development=True)
    arguments(parser, development=True)
    args = parser.parse_args()
    release_build.configure(args, host_required=True)
    build(args, args.target, args.part)


if __name__ == "__main__":
    main()
