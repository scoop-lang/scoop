#!/usr/bin/env python3
"""Prepare Scoop's vendored OpenSSL headers and static libraries for one target."""

import argparse
import os
import platform
import shlex
import shutil
import subprocess
import tarfile
import tomllib
from pathlib import Path

from build_support import (
    RELEASE_CONFIG,
    ROOT,
    build_lock,
    cpu_flag,
    metadata,
    reusable,
    save_record,
    select_cross_compiler,
)
from library_sources import BASE
from target_catalog import (
    ANDROID_TARGET,
    ARMHF_TARGETS,
    CROSS_NATIVE_TARGETS,
    HMOS_TARGET,
    IOS_NATIVE_TARGETS,
    NATIVE_TARGETS,
    ios_sdk,
    native_configuration,
)

VERSION = "3.5.9"
# Configure names are OpenSSL recipe choices, keyed by actual machine/environment.
CONFIGURATIONS = {
    ("Darwin", "aarch64"): "darwin64-arm64-cc",
    ("Darwin", "x86_64"): "darwin64-x86_64-cc",
    ("LinuxGnu", "aarch64"): "linux-aarch64",
    ("LinuxMusl", "aarch64"): "linux-aarch64",
    ("LinuxGnu", "x86_64"): "linux-x86_64",
    ("LinuxMusl", "x86_64"): "linux-x86_64",
    ("MicrosoftUcrt", "x86_64"): "VC-WIN64A",
    ("LlvmMingwMsvcrt", "x86_64"): "mingw64",
    ("LlvmMingwUcrt", "x86_64"): "mingw64",
}
TARGETS = {
    name: (CONFIGURATIONS[(target["native_environment"], target["arch"])], cc, host)
    for name, (host, cc) in NATIVE_TARGETS.items()
    for target in [native_configuration(name)]
}

for name, (host, cc) in IOS_NATIVE_TARGETS.items():
    config = "ios64-xcrun" if ios_sdk(name) == "iphoneos" else "iossimulator-arm64-xcrun"
    TARGETS[name] = (config, cc, host)

# Both mobile builds use an explicit Clang triple and SDK. The OpenSSL
# android-arm64 recipe instead probes for a full NDK and its host tools.
TARGETS.update(dict.fromkeys((ANDROID_TARGET, HMOS_TARGET), ("linux-aarch64", "clang", None)))
TARGETS.update(dict.fromkeys(ARMHF_TARGETS, ("linux-armv4", "clang", None)))

OPTIONS = [
    "no-shared",
    "no-module",
    "no-dso",
    "no-engine",
    "no-autoload-config",
    "no-tests",
    "no-apps",
    "no-docs",
]


def compiler_flags(target):
    if target in ARMHF_TARGETS:
        return ["-fPIC"]
    config, _, host = TARGETS[target]
    release = tomllib.loads(RELEASE_CONFIG.read_text())["targets"][target]
    architecture = native_configuration(target)["arch"]
    flags = [] if host == "Windows" else ["-fPIC"]
    if target in IOS_NATIVE_TARGETS:
        deployment = os.environ.get("IPHONEOS_DEPLOYMENT_TARGET") or release["minimum_os"]
        flag = (
            "-mios-simulator-version-min"
            if ios_sdk(target) == "iphonesimulator"
            else "-miphoneos-version-min"
        )
        flags.append(f"{flag}={deployment}")
    elif host == "Darwin":
        baseline = release["minimum_os"]
        flags.append("-mmacosx-version-min=" + os.environ.get("MACOSX_DEPLOYMENT_TARGET", baseline))
        # Apple's default CPU includes the AES/SHA features used by OpenSSL's
        # assembly. Scoop's generic backend CPU would disable those features.
        if architecture != "aarch64" or release["cpu"] != "generic":
            flags.append(cpu_flag(architecture, release["cpu"]))
    elif config == "VC-WIN64A":
        flags.extend(("/MD", "/D_WIN32_WINNT=0x0a00"))
    else:
        flags.append(cpu_flag(architecture, release["cpu"]))
        if config == "mingw64":
            flags.append("-D_WIN32_WINNT=0x0a00")
    return flags


def install_msvc(source, objects, prefix):
    headers = prefix / "include/openssl"
    files = [
        (header, headers / header.name)
        for directory in (source, objects)
        for header in sorted((directory / "include/openssl").glob("*.h"))
        if not header.name.startswith("__DECC_")
    ]
    files.extend(
        (objects / f"lib{name}.lib", prefix / "lib" / f"lib{name}.a") for name in ("ssl", "crypto")
    )
    pdb = objects / "ossl_static.pdb"
    if pdb.exists():
        files.append((pdb, prefix / "lib" / pdb.name))
    # clang-cl embeds CodeView in the objects and does not emit the compiler PDB
    # that upstream's NMake install_dev unconditionally tries to copy.
    for source_file, destination in files:
        destination.parent.mkdir(parents=True, exist_ok=True)
        temporary = destination.with_suffix(destination.suffix + ".new")
        shutil.copy2(source_file, temporary)
        temporary.replace(destination)


def prepare(args):
    config, default_cc, host = TARGETS[args.target]
    msvc = config == "VC-WIN64A"
    mingw = config == "mingw64"
    cross = args.target in CROSS_NATIVE_TARGETS
    windows_posix = platform.system() == "Windows" and (mingw or cross)
    archive = BASE / f"vendor/openssl/openssl-{VERSION}.tar.gz"
    build = args.build_dir
    prefix = args.prefix
    inputs = {
        "archive": metadata(archive),
        "scripts": [
            metadata(path) for path in (__file__, RELEASE_CONFIG, ROOT / "scripts/build_support.py")
        ],
        "target": args.target,
        "target_configuration": native_configuration(args.target),
        "config": config,
        "cc": args.cc or default_cc,
        "native_sysroot": str(args.native_sysroot) if cross else None,
        "perl": args.perl,
        "make": args.make or ("nmake" if msvc else "make"),
        "shell": args.shell or ("sh" if windows_posix else None),
        "prefix": str(prefix),
        "options": OPTIONS,
        "environment": {
            name: os.environ.get(name)
            for name in (
                "PATH",
                "CFLAGS",
                "CPPFLAGS",
                "LDFLAGS",
                "AR",
                "RANLIB",
                "PERL5LIB",
                "INCLUDE",
                "LIB",
                "LIBPATH",
                "CL",
                "_CL_",
                "MACOSX_DEPLOYMENT_TARGET",
                "IPHONEOS_DEPLOYMENT_TARGET",
                "MSYS2_ENV_CONV_EXCL",
            )
        },
    }
    record = build / "inputs.json"
    outputs = [
        prefix / name for name in ("include/openssl/ssl.h", "lib/libssl.a", "lib/libcrypto.a")
    ]
    if not args.rebuild and reusable(record, inputs, outputs):
        print(f"Reusing {args.target} OpenSSL {VERSION}: {prefix}", flush=True)
        return

    tools = {}
    for name in ("cc", "perl", "make", "shell"):
        if inputs[name] is not None:
            path = shutil.which(inputs[name])
            if path is None:
                raise ValueError(f"OpenSSL preparation requires {name}: {inputs[name]}")
            tools[name] = Path(path).absolute().as_posix()
    scratch = build / "scratch"
    scratch.mkdir(parents=True, exist_ok=True)
    environment = dict(
        os.environ, TMPDIR=str(scratch), TEMP=str(scratch), TMP=str(scratch), CC=tools["cc"]
    )
    if args.target in IOS_NATIVE_TARGETS:
        environment["SDKROOT"] = subprocess.check_output(
            ["xcrun", "--sdk", ios_sdk(args.target), "--show-sdk-path"], text=True
        ).strip()
    make = [tools["make"]]
    configure_prefix = prefix.as_posix()
    if platform.system() == "Windows":
        search_paths = [str(Path(tools["cc"]).parent)]
        if windows_posix:
            # Make recipes need the utilities beside the selected MSYS shell.
            search_paths.append(str(Path(tools["shell"]).parent))
        environment["PATH"] = os.pathsep.join((*search_paths, environment["PATH"]))
    if msvc:
        environment["VSLANG"] = "1033"
        make.append("/NOLOGO")
        for name in ("nasm", "lib", "link"):
            path = shutil.which(name, path=environment["PATH"])
            if path is None:
                raise ValueError(f"Windows OpenSSL preparation requires {name}")
            tools[name] = path
    if mingw or cross:
        environment["CC"] = shlex.quote(tools["cc"])
        suffix = ".exe" if os.name == "nt" else ""
        for name in ("ar", "ranlib"):
            path = Path(tools["cc"]).parent / ("llvm-" + name + suffix)
            if not path.is_file():
                raise ValueError(f"the selected LLVM prefix is missing {path.name}")
            tools[name] = path.as_posix()
            environment[name.upper()] = shlex.quote(tools[name])
    if cross:
        environment["CC"] = shlex.join(
            [
                tools["cc"],
                "--target=" + native_configuration(args.target)["llvm_triple"],
                "--sysroot=" + args.native_sysroot.as_posix(),
                *(["-fno-emulated-tls"] if args.target == HMOS_TARGET else []),
            ]
        )
    if windows_posix:
        environment["SHELL"] = tools["shell"]
        # A native GNU Make must also invoke the selected MSYS Perl and shell.
        make.extend((f"SHELL={tools['shell']}", f"PERL={shlex.quote(tools['perl'])}"))
        prefix.mkdir(parents=True, exist_ok=True)
        configure_prefix = subprocess.check_output(
            [tools["perl"], "-MCwd=abs_path", "-e", "print abs_path($ARGV[0])", str(prefix)],
            env=environment,
            text=True,
            encoding="utf-8",
        )
    sources = build / "source"
    source = sources / f"openssl-{VERSION}"
    # The complete upstream archive remains the source input for every target.
    with tarfile.open(archive) as upstream:
        upstream.extractall(sources, filter="data")
    objects = build / "objects"
    objects.mkdir(exist_ok=True)
    if (objects / "Makefile").exists():
        subprocess.run([*make, "clean"], cwd=objects, env=environment, check=True)
    command = [
        tools["perl"],
        (source / "Configure").as_posix(),
        config,
        f"--prefix={configure_prefix}",
        "--libdir=lib",
        *OPTIONS,
        *compiler_flags(args.target),
    ]
    subprocess.run(command, cwd=objects, env=environment, check=True)
    subprocess.run(
        [*make, *([] if msvc else [f"-j{args.jobs}"]), "build_libs"],
        cwd=objects,
        env=environment,
        check=True,
    )
    if msvc:
        install_msvc(source, objects, prefix)
    else:
        subprocess.run([*make, "install_dev"], cwd=objects, env=environment, check=True)
    save_record(record, inputs, objects, tools=tools.values())
    print(f"Installed {args.target} OpenSSL {VERSION}: {prefix}", flush=True)
    print(f"Default Scoop library directory: {prefix / 'lib'}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=TARGETS)
    parser.add_argument("--build-dir", type=Path)
    parser.add_argument("--prefix", type=Path)
    parser.add_argument("--cc", help="Compiler for the selected target libc")
    parser.add_argument("--perl", default="perl")
    parser.add_argument("--make")
    parser.add_argument("--shell", help="Unix shell for LLVM-MinGW or cross builds on Windows")
    parser.add_argument("--native-sysroot", type=Path, help="target C SDK sysroot")
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 1, 8))
    parser.add_argument("--rebuild", action="store_true")
    args = parser.parse_args()
    host = TARGETS[args.target][2]
    if host is not None and platform.system() != host:
        parser.error(f"prepare {args.target} on a {host} build host")
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if "llvm-mingw" in args.target and not args.cc:
        parser.error("--cc must select clang.exe from the LLVM-MinGW prefix for this CRT")
    args.build_dir = (args.build_dir or ROOT / "tmp/openssl" / args.target).resolve()
    args.prefix = (args.prefix or ROOT / "sysroot/lib" / args.target / "openssl").resolve()
    select_cross_compiler(parser, args, args.prefix.parent)
    args.build_dir.mkdir(parents=True, exist_ok=True)
    with build_lock(args.build_dir / "build.lock"):
        prepare(args)


if __name__ == "__main__":
    main()
