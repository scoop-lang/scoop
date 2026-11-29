#!/usr/bin/env python3
"""Prepare the fixed uriparser static URI library for one Scoop target."""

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
from target_catalog import (
    HMOS_NATIVE_TARGETS,
    HMOS_TARGET,
    IOS_NATIVE_TARGETS,
    NATIVE_TARGETS,
    ios_sdk,
    native_configuration,
)

TARGETS = NATIVE_TARGETS | IOS_NATIVE_TARGETS | HMOS_NATIVE_TARGETS

VERSION = "1.0.2"

OPTIONS = {
    "CMAKE_BUILD_TYPE": "MinSizeRel",
    "CMAKE_POSITION_INDEPENDENT_CODE": "ON",
    "URIPARSER_SHARED_LIBS": "OFF",
    "URIPARSER_BUILD_DOCS": "OFF",
    "URIPARSER_BUILD_TESTS": "OFF",
    "URIPARSER_BUILD_FUZZERS": "OFF",
    "URIPARSER_BUILD_TOOLS": "OFF",
    "URIPARSER_BUILD_CHAR": "ON",
    "URIPARSER_BUILD_WCHAR_T": "OFF",
}


def prepare(args):
    host, default_cc = TARGETS[args.target]
    archive = ROOT / f"sysroot/vendor/uriparser/uriparser-{VERSION}.tar.xz"
    build = args.build_dir
    prefix = args.prefix
    inputs = {
        "archive": metadata(archive),
        "scripts": [metadata(path) for path in (__file__, RELEASE_CONFIG)],
        "support": metadata(ROOT / "scripts/build_support.py"),
        "target": args.target,
        "target_configuration": native_configuration(args.target),
        "prefix": str(prefix),
        "cc": args.cc or default_cc,
        "native_sysroot": str(args.native_sysroot) if args.target == HMOS_TARGET else None,
        "options": OPTIONS,
        "environment": {
            name: os.environ.get(name)
            for name in ("PATH", "CFLAGS", "LDFLAGS", "INCLUDE", "LIB", "LIBPATH", "CL", "_CL_")
        },
        "deployment": os.environ.get(
            "IPHONEOS_DEPLOYMENT_TARGET"
            if args.target in IOS_NATIVE_TARGETS
            else "MACOSX_DEPLOYMENT_TARGET"
        )
        if host == "Darwin"
        else None,
    }
    record = build / "inputs.json"
    outputs = [
        prefix / name
        for name in (
            "include/uriparser/Uri.h",
            "liburiparser.a",
        )
    ]
    if reusable(record, inputs, outputs):
        print(f"Reusing {args.target} uriparser {VERSION}: {prefix}", flush=True)
        return

    cc = shutil.which(inputs["cc"])
    cmake = shutil.which("cmake")
    if not cc or not cmake:
        raise ValueError("the selected C compiler and cmake must be installed")
    windows_host = platform.system() == "Windows"
    ninja = shutil.which("ninja") if windows_host else None
    if windows_host and not ninja:
        raise ValueError("Windows uriparser preparation requires Ninja")
    source = build / f"uriparser-{VERSION}"
    source_record = build / "source.json"
    if not source_record.exists() or json.loads(source_record.read_text()) != inputs["archive"]:
        if source.exists():
            shutil.rmtree(source)
        with tarfile.open(archive) as package:
            package.extractall(build, filter="data")
        source_record.write_text(json.dumps(inputs["archive"]) + "\n")

    release = tomllib.loads(RELEASE_CONFIG.read_text())["targets"][args.target]
    stage = build / "stage"
    options = dict(
        OPTIONS,
        CMAKE_C_COMPILER=cc,
        CMAKE_INSTALL_PREFIX=str(stage),
        CMAKE_INSTALL_LIBDIR="lib",
        CMAKE_C_FLAGS=cpu_flag(native_configuration(args.target)["arch"], release["cpu"]),
    )
    msvc = native_configuration(args.target)["native_environment"] == "MicrosoftUcrt"
    if ninja:
        options["CMAKE_MAKE_PROGRAM"] = ninja
    if host == "Windows":
        options["CMAKE_SYSTEM_NAME"] = "Windows"
        options["CMAKE_POSITION_INDEPENDENT_CODE"] = "OFF"
        options["CMAKE_C_FLAGS"] += " -D_WIN32_WINNT=0x0a00"
        if msvc:
            options["CMAKE_C_FLAGS"] = "/D_WIN32_WINNT=0x0a00"
            options["CMAKE_C_COMPILER_TARGET"] = native_configuration(args.target)["llvm_triple"]
            options["URIPARSER_MSVC_STATIC_CRT"] = "OFF"
        else:
            options["CMAKE_C_COMPILER_TARGET"] = native_configuration(args.target)["llvm_triple"]
    if host == "Darwin":
        options["CMAKE_OSX_ARCHITECTURES"] = apple_architecture(
            native_configuration(args.target)["arch"]
        )
        options["CMAKE_OSX_DEPLOYMENT_TARGET"] = inputs["deployment"] or release["minimum_os"]
        if args.target in IOS_NATIVE_TARGETS:
            options.update(CMAKE_SYSTEM_NAME="iOS", CMAKE_OSX_SYSROOT=ios_sdk(args.target))
    if args.target == HMOS_TARGET:
        configure_hmos_cmake(options, cc, args.native_sysroot)
        # OHOS does not declare reallocarray; a static try_compile cannot detect
        # missing symbols. Select upstream's checked allocation implementation.
        options["HAVE_REALLOCARRAY"] = "OFF"
    scratch = build / "scratch"
    scratch.mkdir(exist_ok=True)
    environment = dict(os.environ, TMPDIR=str(scratch), TEMP=str(scratch), TMP=str(scratch))
    if windows_host:
        environment["PATH"] = str(Path(cc).parent) + os.pathsep + environment["PATH"]
    objects = build / "objects"
    configure_cmake(
        [
            cmake,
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
            "uriparser",
            "--parallel",
            str(args.jobs),
        ],
        check=True,
        env=environment,
    )
    subprocess.run(
        [cmake, "--install", str(objects)],
        check=True,
        env=environment,
    )
    prefix.mkdir(parents=True, exist_ok=True)
    library = stage / "lib" / ("uriparser.lib" if msvc else "liburiparser.a")
    temporary = (prefix / "liburiparser.a").with_suffix(".a.new")
    shutil.copy2(library, temporary)
    temporary.replace(prefix / "liburiparser.a")
    shutil.copytree(stage / "include/uriparser", prefix / "include/uriparser", dirs_exist_ok=True)
    tools = [cc, cmake]
    if args.target == HMOS_TARGET:
        tools += [options["CMAKE_AR"], options["CMAKE_RANLIB"]]
    if ninja:
        tools.append(ninja)
    save_record(record, inputs, objects, tools=tools)
    print(f"Prepared {args.target} uriparser {VERSION}: {prefix}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--build-dir", type=Path, required=True)
    parser.add_argument("--prefix", type=Path)
    parser.add_argument("--cc")
    parser.add_argument("--native-sysroot", type=Path, help="OHOS native SDK sysroot")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 6))
    args = parser.parse_args()
    host, _ = TARGETS[args.target]
    if host is not None and platform.system() != host:
        parser.error(f"prepare {args.target} on a {host} build host")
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
