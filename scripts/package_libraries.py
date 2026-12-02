"""Select the installable subset of one prepared target sysroot."""

from pathlib import Path

from build_rust_text import HEADER as TEXT_HEADER
from build_rust_text import LIBRARY as TEXT_LIBRARY
from build_skia import LIBRARY as SKIA_LIBRARY
from compression_backends import PACKAGES
from prepare_gtk import LINK_INPUTS as GTK_LIBRARIES
from prepare_tray import LINK_INPUTS as TRAY_LIBRARIES
from target_catalog import HMOS_TARGET, LINUX_GNU_TARGETS, TARGETS, linux_compiler_builtins


def library_files(sysroot, target, group, cones):
    lib = Path("lib") / target
    names = [f"{cone}.slib" for cone in cones]
    if group == "lib-gui":
        names.append(SKIA_LIBRARY)
        if target in LINUX_GNU_TARGETS:
            names.extend((*GTK_LIBRARIES, *TRAY_LIBRARIES))
    else:
        system = TARGETS[target]["os"]
        archive = "runtime.lib" if system == "windows" else "runtime.a"
        for variant in (
            "runtime",
            "runtime-stress",
            "runtime-startup-stats",
            "runtime-stress-startup-stats",
        ):
            names.extend((variant + "/" + archive, variant + "/index.cbor"))
        names.extend(
            [
                TEXT_LIBRARY,
                "liburiparser.a",
                "libpcre2-8.a",
                "openssl/lib/libcrypto.a",
                "openssl/lib/libssl.a",
                "nghttp2/lib/libnghttp2.a",
            ]
        )
        for package in PACKAGES:
            names.extend(package["libraries"])
        if system in ("linux", "windows"):
            names.append("unwind/lib/libunwind.a")
        if builtins := linux_compiler_builtins(target):
            names.append("unwind/lib/" + builtins)
        if target == HMOS_TARGET:
            names += [
                "include/" + name
                for name in (
                    TEXT_HEADER,
                    "pcre2.h",
                    "zstd.h",
                    "zdict.h",
                    "zstd_errors.h",
                    "zlib-ng.h",
                    "zconf-ng.h",
                    "zlib_name_mangling-ng.h",
                    "uriparser",
                    "brotli",
                )
            ]
            names += ["openssl/include", "nghttp2/include"]
    return [(sysroot / lib / name, lib / name) for name in names]
