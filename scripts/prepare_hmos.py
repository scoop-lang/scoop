"""Stage host-independent HarmonyOS ARM64 native resources from an explicit SDK."""

import argparse
import shutil
from pathlib import Path

import release_build
from build_support import ROOT, build_lock

TARGET = "aarch64-unknown-linux-ohos"
SDK_TARGET = "aarch64-linux-ohos"
CXX_LIBRARIES = ("libc++_static.a", "libc++abi.a", "libunwind.a", "libc++_shared.so")
COMPILER_RT = ("libclang_rt.builtins.a", "clang_rt.crtbegin.o", "clang_rt.crtend.o")


def stage_native_sdk(sdk, destination):
    """Copy target inputs only; Clang and all other host programs stay in the SDK."""
    resources = [
        path / "lib" / SDK_TARGET
        for path in (sdk / "llvm/lib/clang").iterdir()
        if (path / "lib" / SDK_TARGET / "libclang_rt.builtins.a").is_file()
    ]
    if len(resources) != 1:
        raise ValueError(f"expected one OHOS compiler-rt directory in {sdk / 'llvm/lib/clang'}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    directories = [
        Path("sysroot/usr/include"),
        Path("sysroot/usr/lib") / SDK_TARGET,
        Path("llvm/include/libcxx-ohos"),
    ]
    files = [Path("NOTICE.txt"), Path("llvm/NOTICE"), Path("oh-uni-package.json")]
    files += [Path("llvm/lib") / SDK_TARGET / name for name in CXX_LIBRARIES]
    files += [resources[0].relative_to(sdk) / name for name in COMPILER_RT]

    def ignored(_directory, names):
        return [name for name in names if name.endswith("-linux-ohos") and name != SDK_TARGET]

    record = destination.parent / (destination.name + "-inputs.json")
    with build_lock(record.with_suffix(".lock")):
        inputs = release_build.file_inputs(
            [*(sdk / path for path in [*directories, *files]), Path(__file__)],
            ignored,
        )
        if release_build.matches(
            record, inputs, [destination / name for name in [*directories, *files]]
        ):
            return destination / "sysroot"
        with release_build.stage_directory(destination) as staged:
            for path in directories:
                shutil.copytree(sdk / path, staged / path, ignore=ignored)
            for path in files:
                (staged / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(sdk / path, staged / path)
        release_build.save_inputs(record, inputs)
    return destination / "sysroot"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native-sdk", type=Path, required=True)
    parser.add_argument("--sysroot", type=Path, default=ROOT / "sysroot")
    args = parser.parse_args()
    destination = args.sysroot.resolve() / "lib" / TARGET / "native"
    print(stage_native_sdk(args.native_sdk.resolve(), destination))


if __name__ == "__main__":
    main()
