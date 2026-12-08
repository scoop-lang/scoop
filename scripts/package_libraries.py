"""Select the installable subset of one prepared target sysroot."""

from pathlib import Path

from build_skia import LIBRARY as SKIA_LIBRARY
from compression_backends import PACKAGES
from prepare_gtk import LINK_INPUTS as GTK_LIBRARIES
from prepare_tray import LINK_INPUTS as TRAY_LIBRARIES
from target_catalog import HMOS_TARGET, LINUX_GNU_TARGETS, TARGETS, linux_compiler_builtins


def library_files(sysroot, target, group, cones):
    lib = Path("lib") / target
    archive = "runtime.lib" if TARGETS[target]["os"] == "windows" else "runtime.a"
    variants = (
        "runtime",
        "runtime-stress",
        "runtime-startup-stats",
        "runtime-stress-startup-stats",
    )
    if group == "lib-profiling":
        lib /= "profiling"
        names = [
            path
            for cone in cones
            for path in (
                f"instrumented/{cone}.slib",
                f"instrumented/{cone}.slib.profile.json",
                f"release/{cone}.slib",
            )
        ]
        names.extend(
            f"{variant}/{file}"
            for variant in variants
            for file in (archive, "index.cbor", "profile.a")
        )
        return [(sysroot / lib / name, lib / name) for name in names]
    names = [f"{cone}.slib" for cone in cones]
    if group == "lib-gui":
        names.append(SKIA_LIBRARY)
        if target in LINUX_GNU_TARGETS:
            names.extend((*GTK_LIBRARIES, *TRAY_LIBRARIES))
    else:
        system = TARGETS[target]["os"]
        for variant in variants:
            names.extend((variant + "/" + archive, variant + "/index.cbor"))
        names.extend(
            [
                "libpcre2-8.a",
                "openssl/lib/libcrypto.a",
                "openssl/lib/libssl.a",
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
                    "pcre2.h",
                    "zstd.h",
                    "zdict.h",
                    "zstd_errors.h",
                    "zlib-ng.h",
                    "zconf-ng.h",
                    "zlib_name_mangling-ng.h",
                    "brotli",
                )
            ]
            names += ["openssl/include"]
    return [(sysroot / lib / name, lib / name) for name in names]
