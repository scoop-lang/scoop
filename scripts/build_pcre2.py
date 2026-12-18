#!/usr/bin/env python3
"""Prepare the fixed PCRE2-8 static library for one Scoop target."""

import argparse
import json
import os
import platform
import shutil
import subprocess
import tarfile
import tomllib
from pathlib import Path

from build_support import (
    RELEASE_CONFIG,
    ROOT,
    apple_architecture,
    build_lock,
    configure_cmake,
    configure_hmos_cmake,
    cpu_flag,
    hmos_compiler,
    metadata,
    reusable,
    save_record,
)
from library_sources import BASE
from target_catalog import (
    COMPILATION_TARGETS,
    HMOS_NATIVE_TARGETS,
    HMOS_TARGET,
    IOS_NATIVE_TARGETS,
    NATIVE_TARGETS,
    WASM_GC,
    ios_sdk,
    native_configuration,
)

TARGETS = NATIVE_TARGETS | IOS_NATIVE_TARGETS | HMOS_NATIVE_TARGETS | {WASM_GC: (None, "emcc")}

VERSION = "10.49"

OPTIONS = {
    "CMAKE_BUILD_TYPE": "Release",
    "BUILD_SHARED_LIBS": "OFF",
    "BUILD_STATIC_LIBS": "ON",
    "PCRE2_STATIC_PIC": "ON",
    "PCRE2_BUILD_PCRE2_8": "ON",
    "PCRE2_BUILD_PCRE2_16": "OFF",
    "PCRE2_BUILD_PCRE2_32": "OFF",
    "PCRE2_BUILD_PCRE2GREP": "OFF",
    "PCRE2_BUILD_TESTS": "OFF",
    "PCRE2_SUPPORT_JIT": "ON",
    "PCRE2_SUPPORT_UNICODE": "ON",
}


def prepare(args):
    archive = BASE / f"vendor/pcre2/pcre2-{VERSION}.tar.bz2"
    build = args.build_dir
    prefix = args.prefix
    host, default_cc = TARGETS[args.target]
    wasm = args.target == WASM_GC
    configuration = COMPILATION_TARGETS[args.target] if wasm else native_configuration(args.target)
    inputs = {
        "archive": metadata(archive),
        "scripts": [
            metadata(path) for path in (__file__, RELEASE_CONFIG, ROOT / "scripts/build_support.py")
        ],
        "target": args.target,
        "target_configuration": configuration,
        "prefix": str(prefix),
        "cc": args.cc or default_cc,
        "native_sysroot": str(args.native_sysroot) if args.target == HMOS_TARGET else None,
        "options": OPTIONS,
        "path": os.environ.get("PATH"),
        "msvc_environment": {
            name: os.environ.get(name) for name in ("INCLUDE", "LIB", "LIBPATH", "CL", "_CL_")
        }
        if host == "Windows"
        else None,
        "deployment": os.environ.get(
            "IPHONEOS_DEPLOYMENT_TARGET"
            if args.target in IOS_NATIVE_TARGETS
            else "MACOSX_DEPLOYMENT_TARGET"
        )
        if host == "Darwin"
        else None,
    }
    record = build / "inputs.json"
    outputs = [prefix / "libpcre2-8.a", prefix / "include/pcre2.h"]
    if reusable(record, inputs, outputs):
        print(f"Reusing {args.target} PCRE2 {VERSION}: {prefix}", flush=True)
        return

    cc = shutil.which(inputs["cc"])
    cmake = shutil.which("cmake")
    if not cc or not cmake:
        raise ValueError("the selected C compiler and cmake must be installed")
    windows_host = platform.system() == "Windows"
    ninja = shutil.which("ninja") if windows_host else None
    if windows_host and not ninja:
        raise ValueError("Windows PCRE2 preparation requires Ninja")
    source = build / f"pcre2-{VERSION}"
    source_record = build / "source.json"
    if not source_record.exists() or json.loads(source_record.read_text()) != inputs["archive"]:
        if source.exists():
            shutil.rmtree(source)
        with tarfile.open(archive) as package:
            package.extractall(build, filter="data")
        source_record.write_text(json.dumps(inputs["archive"]) + "\n")

    options = dict(OPTIONS, CMAKE_C_COMPILER=cc)
    configure = [cmake]
    if wasm:
        emcmake = shutil.which("emcmake")
        if not emcmake:
            raise ValueError("Wasm PCRE2 preparation requires emcmake in PATH")
        configure.insert(0, emcmake)
        options["CMAKE_C_FLAGS"] = "-sSUPPORT_LONGJMP=wasm -sWASM_LEGACY_EXCEPTIONS=0"
        options["PCRE2_SUPPORT_JIT"] = "OFF"
    else:
        release = tomllib.loads(RELEASE_CONFIG.read_text())["targets"][args.target]
        options["CMAKE_C_FLAGS"] = cpu_flag(configuration["arch"], release["cpu"])
    if ninja:
        options["CMAKE_MAKE_PROGRAM"] = ninja
    msvc = not wasm and configuration["native_environment"] == "MicrosoftUcrt"
    if host == "Windows":
        options["CMAKE_SYSTEM_NAME"] = "Windows"
        options["PCRE2_STATIC_PIC"] = "OFF"
        options["CMAKE_C_FLAGS"] += " -D_WIN32_WINNT=0x0a00"
        if msvc:
            options["CMAKE_C_FLAGS"] = "/D_WIN32_WINNT=0x0a00"
            options["CMAKE_C_COMPILER_TARGET"] = native_configuration(args.target)["llvm_triple"]
            options["CMAKE_MSVC_RUNTIME_LIBRARY"] = "MultiThreadedDLL"
        else:
            options["CMAKE_C_COMPILER_TARGET"] = native_configuration(args.target)["llvm_triple"]
    if host == "Darwin":
        options["CMAKE_OSX_ARCHITECTURES"] = apple_architecture(
            native_configuration(args.target)["arch"]
        )
        options["CMAKE_OSX_DEPLOYMENT_TARGET"] = inputs["deployment"] or release["minimum_os"]
        if args.target in IOS_NATIVE_TARGETS:
            options.update(CMAKE_SYSTEM_NAME="iOS", CMAKE_OSX_SYSROOT=ios_sdk(args.target))
            options["PCRE2_SUPPORT_JIT"] = "OFF"
    if args.target == HMOS_TARGET:
        configure_hmos_cmake(options, cc, args.native_sysroot)
        options["PCRE2_SUPPORT_JIT"] = "OFF"
    scratch = build / "scratch"
    scratch.mkdir(exist_ok=True)
    environment = dict(os.environ, TMPDIR=str(scratch), TEMP=str(scratch), TMP=str(scratch))
    if windows_host:
        environment["PATH"] = str(Path(cc).parent) + os.pathsep + environment["PATH"]
    objects = build / "objects"
    configure_cmake(
        [
            *configure,
            "-G",
            "Ninja" if windows_host else "Unix Makefiles",
            "-S",
            str(source),
            "-B",
            str(objects),
            *(f"-D{key}={value}" for key, value in options.items()),
        ],
        env=environment,
    )
    subprocess.run(
        [
            cmake,
            "--build",
            str(objects),
            "--target",
            "pcre2-8-static",
            "--parallel",
            str(args.jobs),
        ],
        env=environment,
        check=True,
    )
    for built, output in zip(
        (
            objects / ("pcre2-8-static.lib" if msvc else "libpcre2-8.a"),
            objects / "interface/pcre2.h",
        ),
        outputs,
        strict=True,
    ):
        output.parent.mkdir(parents=True, exist_ok=True)
        temporary = output.with_suffix(output.suffix + ".new")
        shutil.copy2(built, temporary)
        temporary.replace(output)
    tools = [cc, *configure]
    if args.target == HMOS_TARGET:
        tools += [options["CMAKE_AR"], options["CMAKE_RANLIB"]]
    if ninja:
        tools.append(ninja)
    save_record(record, inputs, objects, tools=tools)
    print(f"Prepared {args.target} PCRE2 {VERSION}: {prefix}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--build-dir", required=True, type=Path)
    parser.add_argument("--prefix", type=Path)
    parser.add_argument("--cc")
    parser.add_argument("--native-sysroot", type=Path, help="OHOS native SDK sysroot")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 6))
    args = parser.parse_args()
    if TARGETS[args.target][0] is not None and platform.system() != TARGETS[args.target][0]:
        parser.error(f"prepare {args.target} on a {TARGETS[args.target][0]} build host")
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if "llvm-mingw" in args.target and not args.cc:
        parser.error("--cc must select clang.exe from the LLVM-MinGW prefix for this CRT")
    args.build_dir = args.build_dir.resolve()
    args.prefix = (args.prefix or ROOT / "sysroot/lib" / args.target).resolve()
    if args.target == HMOS_TARGET:
        args.native_sysroot = (args.native_sysroot or args.prefix / "native/sysroot").resolve()
        args.cc = hmos_compiler(args.cc)
    elif args.native_sysroot is not None:
        parser.error("--native-sysroot is only used for the HMOS target")
    args.build_dir.mkdir(parents=True, exist_ok=True)
    with build_lock(args.build_dir / "build.lock"):
        prepare(args)


if __name__ == "__main__":
    main()
