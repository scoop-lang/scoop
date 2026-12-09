"""Select Windows host compilers and install their native development resources."""

import os
import shutil
from pathlib import Path

import package_licenses
import release_build
from build_llvm import VERSION
from target_catalog import llvm_mingw_resource_triple, native_configuration


def arguments(parser, *, development=False):
    parser.add_argument(
        "--mingw-msvcrt", type=Path, help="LLVM-MinGW MSVCRT prefix for Windows packaging"
    )
    parser.add_argument(
        "--mingw-ucrt", type=Path, help="LLVM-MinGW UCRT prefix for Windows packaging"
    )
    if development:
        parser.add_argument(
            "--windows-perl", default="perl", help="Native Windows Perl for MSVC OpenSSL"
        )
        parser.add_argument("--msys-perl", default="perl", help="MSYS Perl for MinGW OpenSSL")
        parser.add_argument("--msys-make", default="make", help="GNU Make for MinGW OpenSSL")
        parser.add_argument("--msys-shell", default="sh", help="MSYS shell for MinGW OpenSSL")


def mingw_prefix(args, target):
    if native_configuration(target)["native_environment"] == "LlvmMingwMsvcrt":
        return args.mingw_msvcrt
    if native_configuration(target)["native_environment"] == "LlvmMingwUcrt":
        return args.mingw_ucrt
    return None


def host_environment(args, environment):
    args.mingw_ucrt = args.mingw_ucrt.resolve(strict=True)
    binary = args.mingw_ucrt / "bin"
    environment["CARGO_BUILD_TARGET"] = args.host
    environment["CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER"] = str(binary / "clang.exe")
    environment["CC_x86_64_pc_windows_gnullvm"] = str(binary / "clang.exe")
    environment["CXX_x86_64_pc_windows_gnullvm"] = str(binary / "clang++.exe")
    environment["AR_x86_64_pc_windows_gnullvm"] = str(binary / "llvm-ar.exe")
    environment["PATH"] = str(binary) + os.pathsep + environment.get("PATH", "")
    # Build scripts and proc macros still use the MSVC Rust host toolchain.
    # Git Bash puts its unrelated link.exe ahead of the Visual Studio tools.
    if vc_tools := environment.get("VCTOOLSINSTALLDIR"):
        environment["CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER"] = str(
            Path(vc_tools) / "bin/Hostx64/x64/link.exe"
        )


def compiler(args, target):
    prefix = mingw_prefix(args, target)
    if prefix is not None:
        return prefix / "bin/clang.exe"
    return args.llvm_prefix / "bin/clang-cl.exe"


def openssl_arguments(args, target):
    if mingw_prefix(args, target) is None:
        return ["--perl", args.windows_perl]
    return ["--perl", args.msys_perl, "--make", args.msys_make, "--shell", args.msys_shell]


def stage_target_sdk(root, target, args, *, prefix=None):
    prefix = prefix or mingw_prefix(args, target)
    if prefix is None:
        return
    selected = llvm_mingw_resource_triple(native_configuration(target)["arch"])
    destination = root / "lib" / target / "toolchain"
    destination.parent.mkdir(parents=True, exist_ok=True)
    files = [
        path.relative_to(prefix)
        for path in sorted((prefix / selected / "lib").iterdir())
        if path.suffix in (".a", ".lib", ".o") and not path.name.startswith("libunwind")
    ]
    resources = Path("lib/clang") / VERSION.split(".")[0] / "lib/windows"
    arch = native_configuration(target)["arch"]
    files.append(resources / ("libclang_rt.builtins-" + arch + ".a"))
    notice = Path("share/licenses") / ("native-" + target)
    license_root = package_licenses.llvm_mingw_license_root(prefix, arch)
    inputs = release_build.file_inputs(
        [
            prefix / "include",
            *(prefix / file for file in files),
            prefix / "LICENSE.TXT",
            *package_licenses.license_files(license_root),
            Path(__file__),
        ]
    )
    record = destination.parent / "toolchain-inputs.json"
    if release_build.matches(
        record,
        inputs,
        [
            destination / "include/windows.h",
            root / notice / "README.md",
            *(destination / f for f in files),
        ],
    ):
        return
    with release_build.stage_directory(destination) as stage:
        shutil.copytree(prefix / "include", stage / "include")
        for relative in files:
            (stage / relative).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(prefix / relative, stage / relative)
    with release_build.stage_directory(root / notice) as stage:
        package_licenses.collect_mingw(root, prefix, "native-" + target, arch, destination=stage)
    release_build.save_inputs(record, inputs)
