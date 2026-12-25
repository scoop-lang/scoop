"""Stage the open-source Android ARM64 API 30 headers and target link inputs."""

import shutil
from pathlib import Path

import release_build
from build_support import build_lock
from target_catalog import ANDROID_TARGET


def stage_native_sdk(ndk, destination):
    ndk = ndk.resolve()
    prebuilts = list((ndk / "toolchains/llvm/prebuilt").glob("*/sysroot"))
    if len(prebuilts) != 1:
        raise ValueError(f"expected one LLVM sysroot under {ndk}")
    prebuilt = prebuilts[0].parent
    arm64 = Path("sysroot/usr/lib") / ANDROID_TARGET
    include = Path("sysroot/usr/include")
    builtins = list(prebuilt.glob("lib/clang/*/lib/linux/libclang_rt.builtins-aarch64-android.a"))
    if len(builtins) != 1:
        raise ValueError(f"expected one Android ARM64 compiler-rt under {prebuilt}")

    def ignored(directory, names):
        directory = Path(directory)
        if directory == prebuilt / include:
            return [n for n in names if "-linux-android" in n and n != ANDROID_TARGET]
        # Linux ships eight case-only netfilter pairs. Match the NDK for
        # case-insensitive hosts while keeping unpaired names like xt_AUDIT.h.
        if directory.name in ("netfilter", "netfilter_ipv4", "netfilter_ipv6"):
            return [n for n in names if n != n.lower() and n.lower() in names]
        return []

    directories = [include, arm64 / "30"]
    inputs = [
        arm64 / "libc++_static.a",
        arm64 / "libc++abi.a",
        builtins[0].relative_to(prebuilt),
        builtins[0].parent.relative_to(prebuilt) / "aarch64/libunwind.a",
    ]
    files = [(prebuilt / path, path) for path in inputs]
    files.extend((ndk / name, Path(name)) for name in ("NOTICE", "NOTICE.toolchain"))
    record = destination.parent / (destination.name + "-inputs.json")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with build_lock(record.with_suffix(".lock")):
        current = release_build.file_inputs(
            [*(prebuilt / d for d in directories), *(src for src, _ in files), Path(__file__)],
            ignored,
        )
        outputs = [destination / d for d in directories] + [destination / dst for _, dst in files]
        if not release_build.matches(record, current, outputs):
            with release_build.stage_directory(destination) as stage:
                for directory in directories:
                    shutil.copytree(prebuilt / directory, stage / directory, ignore=ignored)
                for source, path in files:
                    (stage / path).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(source, stage / path)
            release_build.save_inputs(record, current)
    return destination / "sysroot"
