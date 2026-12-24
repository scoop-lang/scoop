"""Select the runtime, core libraries and native SDK for one release target."""

from pathlib import Path

from build_support import ROOT
from library_sources import BUNDLED_CONES
from target_catalog import (
    ANDROID_TARGET,
    HMOS_TARGET,
    PROFILING_TARGETS,
    TARGETS,
    UNWIND_TARGETS,
    WASI_TARGETS,
    WASM_GC,
    linux_compiler_builtins,
)


def library_files(sysroot, target):
    lib = Path("lib") / target
    if target == WASM_GC:
        return [
            *((sysroot / lib / f"{cone}.slib", lib / f"{cone}.slib") for cone in BUNDLED_CONES),
            (ROOT / "runtime/wasm/host.mjs", lib / "host.mjs"),
        ]
    facts = TARGETS[target]
    archive = "runtime.lib" if facts["os"] == "windows" else "runtime.a"
    variants = (
        "runtime",
        "runtime-stress",
        "runtime-startup-stats",
        "runtime-stress-startup-stats",
    )
    names = [f"{cone}.slib" for cone in BUNDLED_CONES]
    names.extend(f"{variant}/{name}" for variant in variants for name in (archive, "index.cbor"))
    if target in UNWIND_TARGETS:
        names.append("unwind/lib/libunwind.a")
    if builtins := linux_compiler_builtins(target):
        names.append(f"unwind/lib/{builtins}")
    if target in WASI_TARGETS:
        names.append("native/sysroot")
    if target in (ANDROID_TARGET, HMOS_TARGET):
        names.append("native")
    if facts["native_environment"].startswith("LlvmMingw"):
        names.append("toolchain")
    if target in PROFILING_TARGETS:
        names.extend(
            f"profiling/{variant}/{name}"
            for variant in variants
            for name in (archive, "index.cbor", "profile.a")
        )
        for cone in BUNDLED_CONES:
            names.extend(
                (
                    f"profiling/instrumented/{cone}.slib",
                    f"profiling/instrumented/{cone}.slib.profile.json",
                    f"profiling/release/{cone}.slib",
                )
            )
    return [(sysroot / lib / name, lib / name) for name in names]
