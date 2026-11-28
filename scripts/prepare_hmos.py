"""Stage host-independent HarmonyOS ARM64 native resources from an explicit SDK."""

import argparse
import json
import shutil
import tempfile
import tomllib
from pathlib import Path

from build_support import RELEASE_CONFIG, ROOT

TARGET = "aarch64-unknown-linux-ohos"
SDK_TARGET = "aarch64-linux-ohos"
CXX_LIBRARIES = ("libc++_static.a", "libc++abi.a", "libunwind.a", "libc++_shared.so")
COMPILER_RT = ("libclang_rt.builtins.a", "clang_rt.crtbegin.o", "clang_rt.crtend.o")


def stage_native_sdk(sdk, destination):
    """Copy target inputs only; Clang and all other host programs stay in the SDK."""
    version = json.loads((sdk / "oh-uni-package.json").read_text(encoding="utf-8"))
    expected = tomllib.loads(RELEASE_CONFIG.read_text(encoding="utf-8"))["targets"][TARGET]["sdk"]
    if version["version"] != expected:
        raise ValueError(f"HMOS release resources require SDK {expected}, got {version['version']}")
    resources = [
        path / "lib" / SDK_TARGET
        for path in (sdk / "llvm/lib/clang").iterdir()
        if (path / "lib" / SDK_TARGET / "libclang_rt.builtins.a").is_file()
    ]
    if len(resources) != 1:
        raise ValueError(f"expected one OHOS compiler-rt directory in {sdk / 'llvm/lib/clang'}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="hmos-sdk-", dir=destination.parent) as temporary:
        staged = Path(temporary) / "native"
        for source, relative in (
            (sdk / "sysroot/usr/include", Path("sysroot/usr/include")),
            (sdk / "sysroot/usr/lib" / SDK_TARGET, Path("sysroot/usr/lib") / SDK_TARGET),
            (sdk / "llvm/include/libcxx-ohos", Path("llvm/include/libcxx-ohos")),
        ):
            shutil.copytree(
                source,
                staged / relative,
                ignore=lambda _directory, names: [
                    name for name in names if name.endswith("-linux-ohos") and name != SDK_TARGET
                ],
            )
        for source, names in (
            (sdk / "llvm/lib" / SDK_TARGET, CXX_LIBRARIES),
            (resources[0], COMPILER_RT),
        ):
            directory = staged / source.relative_to(sdk)
            directory.mkdir(parents=True, exist_ok=True)
            for name in names:
                shutil.copy2(source / name, directory / name)
        for name in ("NOTICE.txt", "llvm/NOTICE", "oh-uni-package.json"):
            shutil.copy2(sdk / name, staged / name)
        if destination.exists():
            shutil.rmtree(destination)
        staged.replace(destination)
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
