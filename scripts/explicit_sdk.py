"""Pinned C resources for the release builder and cross-host installation tests."""

import shutil
import tarfile
from pathlib import Path, PurePosixPath

import release_build
from build_support import build_lock, metadata
from download_support import obtain
from target_catalog import TARGETS

ARM_SDK = {
    "gnu": ("glibc", "9b7e25a74e87dac1e05d399444295e254a3073a056101e3197a859490e5701cd"),
    "musl": ("musl", "9147bafae4aa272321a3c6440d04d83b7e23411b2d344f875541d84c4444ba9b"),
}
WASI_SDK = "wasi-sdk-35.0-x86_64-linux"
WASI_LIBC = "1b72a152edb329d7b8400d03d5db85ede3dd13ac"
WASI_NOTICES = {
    "LICENSE": "LICENSE",
    "LICENSE-APACHE": "LICENSE-APACHE",
    "LICENSE-APACHE-LLVM": "LICENSE-APACHE-LLVM",
    "LICENSE-MIT": "LICENSE-MIT",
    "fts/musl-fts/COPYING": "COPYING-musl-fts",
    "libc-bottom-half/cloudlibc/LICENSE": "LICENSE-cloudlibc",
    "libc-top-half/musl/COPYRIGHT": "COPYRIGHT-musl",
}


def copy_member(package, entry, output):
    output.parent.mkdir(parents=True, exist_ok=True)
    with package.extractfile(entry) as source, output.open("wb") as dest:
        shutil.copyfileobj(source, dest)


def arm_sysroot(downloads, work, target):
    """Only C headers, startup objects and libraries are needed on the host."""
    env = TARGETS[target]["env"]
    libc, digest = ARM_SDK[env]
    name = f"armv7-eabihf--{libc}--stable-2026.08-1"
    archive = obtain(
        downloads / (name + ".tar.xz"),
        f"https://toolchains.bootlin.com/downloads/releases/toolchains/armv7-eabihf/tarballs/{name}.tar.xz",
        sha256=digest,
    )
    root = work / name
    stamp = work / (name + ".json")
    work.mkdir(parents=True, exist_ok=True)
    current = {"input": metadata(archive), "recipe": metadata(Path(__file__))}
    with build_lock(work / (name + ".lock")):
        if release_build.matches(stamp, current, [root]):
            return root
        triple = f"arm-buildroot-linux-{env}eabihf"
        sdk = PurePosixPath(name, triple, "sysroot")
        gcc = PurePosixPath(name, "lib/gcc", triple, "15.3.0")
        with release_build.stage_directory(root) as stage, tarfile.open(archive) as package:
            # Materialize target library aliases as files for Windows.
            aliases = []
            for entry in package:
                path = PurePosixPath(entry.name)
                if entry.isdir():
                    continue
                if path.is_relative_to(sdk):
                    relative = path.relative_to(sdk)
                    if not (
                        relative.is_relative_to("usr/include")
                        or relative.parent in (PurePosixPath("lib"), PurePosixPath("usr/lib"))
                    ):
                        continue
                    if relative.name == "terminfo":
                        continue
                elif path.parent == gcc and (path.match("crt*.o") or path.match("libgcc*.a")):
                    relative = PurePosixPath("usr/lib", path.name)
                else:
                    continue
                dest = stage / relative
                if entry.issym():
                    aliases.append((dest, entry.linkname))
                elif entry.isfile() or entry.islnk():
                    copy_member(package, entry, dest)
            for dest, link in aliases:
                source = (dest.parent / link).resolve()
                if source.is_file():
                    shutil.copyfile(source, dest)
            loader = "ld-musl-armhf.so.1" if libc == "musl" else "ld-linux-armhf.so.3"
            (stage / "lib" / loader).chmod(0o755)
        release_build.save_inputs(stamp, current)
    return root


def wasi_sysroot(downloads, native, target):
    """Stage only one preview, with no host executables or C++ resources."""
    sdk = obtain(
        downloads / f"{WASI_SDK}.tar.gz",
        f"https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/{WASI_SDK}.tar.gz",
        sha256="92848e3c1e3ba924d88489232ab916af7e7ff143ae9dd5f0e437ee0ba4e88d72",
    )
    libc = obtain(
        downloads / f"wasi-libc-{WASI_LIBC}.tar.gz",
        f"https://codeload.github.com/WebAssembly/wasi-libc/tar.gz/{WASI_LIBC}",
        sha256="72699965d68c58ec9612c47ca026c1401cd413cfa7d49c1524928e82a392001c",
    )
    license_file = obtain(
        downloads / "compiler-rt-23.1.8-LICENSE.TXT",
        "https://raw.githubusercontent.com/llvm/llvm-project/llvmorg-23.1.8/compiler-rt/LICENSE.TXT",
        sha256="1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d",
    )
    current = {
        "target": target,
        "inputs": [metadata(path) for path in (Path(__file__), sdk, libc, license_file)],
    }
    stamp = native.parent / ".wasi-sdk.json"
    root = native / "sysroot"
    if release_build.matches(stamp, current, [root]):
        return root
    prefix = PurePosixPath(WASI_SDK, "share/wasi-sysroot")
    builtins = PurePosixPath(
        WASI_SDK, "lib/clang/23/lib", TARGETS[target]["llvm_triple"], "libclang_rt.builtins.a"
    )
    with release_build.stage_directory(native) as stage:
        lib = PurePosixPath("lib", target)
        with tarfile.open(sdk) as package:
            for entry in package:
                if not entry.isfile():
                    continue
                path = PurePosixPath(entry.name)
                if path == builtins:
                    relative = lib / "libclang_rt.builtins-wasm32.a"
                elif path.is_relative_to(prefix):
                    relative = path.relative_to(prefix)
                    if relative.parts[0] == "include":
                        directory = relative.parts[1]
                        if directory == "c++" or (
                            directory.startswith("wasm32-") and directory != target
                        ):
                            continue
                    elif relative.parent != lib or not (
                        relative.suffix == ".a" or relative.name == "crt1-command.o"
                    ):
                        continue
                else:
                    continue
                copy_member(package, entry, stage / "sysroot" / relative)
        with tarfile.open(libc) as package:
            for source, name in WASI_NOTICES.items():
                copy_member(package, f"wasi-libc-{WASI_LIBC}/{source}", stage / "wasi-libc" / name)
        (stage / "compiler-rt").mkdir()
        shutil.copyfile(license_file, stage / "compiler-rt/LICENSE.TXT")
    release_build.save_inputs(stamp, current)
    return root
