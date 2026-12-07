"""OHOS GN configuration for Skia's GLES and FreeType backends."""

import os
import shutil
from pathlib import Path

from build_support import cpu_flag, gn_cpu
from target_catalog import native_configuration

FREETYPE = "264b5fbf5b912b39f98d038bf75d39be0a73f21b"
PACKAGES = ((f"freetype-{FREETYPE}", f"freetype-{FREETYPE}", "third_party/externals/freetype"),)
HEADERS = ("third_party/externals/icu/source/common/unicode",)


def configuration(args, release):
    target = native_configuration(args.target)
    cc = shutil.which(args.cc)
    suffix = ".exe" if os.name == "nt" else ""
    cxx = shutil.which(args.cxx or str(Path(cc).with_name("clang++" + suffix))) if cc else None
    ar = shutil.which(str(Path(cc).with_name("llvm-ar" + suffix))) if cc else None
    if not all((cc, cxx, ar)):
        raise ValueError("HMOS Skia preparation requires target Clang, clang++ and llvm-ar")
    flags = [
        "--target=" + target["llvm_triple"],
        "--sysroot=" + args.native_sysroot.as_posix(),
        cpu_flag(target["arch"], release["cpu"]),
        "-fPIC",
        "-fno-emulated-tls",
        "-D_LIBCPP_ENABLE_EXPERIMENTAL",
    ]
    return {
        "target_os": "linux",
        "target_cpu": gn_cpu(target["arch"]),
        "cc": Path(cc).as_posix(),
        "cxx": Path(cxx).as_posix(),
        "ar": Path(ar).as_posix(),
        "skia_use_metal": False,
        "skia_use_gl": True,
        "skia_use_egl": True,
        "skia_gl_standard": "gles",
        "skia_use_fontconfig": False,
        "skia_use_freetype": True,
        "skia_use_system_freetype2": False,
        "extra_cflags": flags,
        "extra_cflags_cc": [
            "-nostdinc++",
            "-isystem",
            (args.native_sysroot.parent / "llvm/include/libcxx-ohos/include/c++/v1").as_posix(),
        ],
        "extra_asmflags": flags,
        "extra_ldflags": flags,
    }, [cc, cxx, ar]
