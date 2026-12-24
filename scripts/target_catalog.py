"""Static target and host facts shared with the compiler, without tool discovery."""

import platform
import tomllib
from pathlib import Path

CATALOG_PATH = Path(__file__).resolve().parent.parent / "compiler/target-data/targets.toml"
with CATALOG_PATH.open("rb") as source:
    _catalog = tomllib.load(source)

TARGETS = {target["canonical"]: target for target in _catalog["targets"]}
WASM_GC = _catalog["wasm_gc"]["canonical"]
COMPILATION_TARGETS = {**TARGETS, WASM_GC: _catalog["wasm_gc"]}
HOSTS = _catalog["hosts"]
HOST_NAMES = tuple(host["rust_target"] for host in HOSTS)
TARGET_FACTS = {
    name: {key: target[key] for key in ("os", "arch", "env")}
    for name, target in COMPILATION_TARGETS.items()
}
_NATIVE_RECIPE_TOOLS = {
    "Darwin": ("Darwin", "clang"),
    "LinuxGnu": ("Linux", "gcc"),
    "LinuxMusl": ("Linux", "musl-gcc"),
    "MicrosoftUcrt": ("Windows", "clang-cl"),
    "LlvmMingwMsvcrt": ("Windows", "clang"),
    "LlvmMingwUcrt": ("Windows", "clang"),
}
# The vendored library recipes cover the desktop distribution targets.
_DISTRIBUTION_TARGETS = {target for host in HOSTS for target in host["distribution_targets"]}
NATIVE_TARGETS = {
    name: _NATIVE_RECIPE_TOOLS[target["native_environment"]]
    for name, target in TARGETS.items()
    if name in _DISTRIBUTION_TARGETS
    and target["os"] != "ios"
    and target["native_environment"] in _NATIVE_RECIPE_TOOLS
}
UNWIND_TARGETS = tuple(
    name
    for name, target in TARGETS.items()
    if target["os"] in ("linux", "windows") and target["exception_model"] != "Explicit"
)
PROFILING_TARGETS = tuple(
    target
    for target in NATIVE_TARGETS
    if TARGETS[target]["os"] in ("darwin", "windows") or TARGETS[target]["arch"] == "x86_64"
)
IOS_TARGETS = tuple(name for name, target in TARGETS.items() if target["os"] == "ios")
IOS_NATIVE_TARGETS = dict.fromkeys(IOS_TARGETS, ("Darwin", "/usr/bin/clang"))
ANDROID_TARGET = "aarch64-linux-android"
HMOS_TARGET = "aarch64-unknown-linux-ohos"
HMOS_PRODUCER = "aarch64-apple-darwin"
ARMHF_TARGETS = tuple(name for name, target in TARGETS.items() if target["arch"] == "armv7")
WASI_TARGETS = tuple(name for name, target in TARGETS.items() if target["os"] == "wasi")
EXPLICIT_TARGETS = ARMHF_TARGETS + WASI_TARGETS
EXPLICIT_PRODUCER = "x86_64-unknown-linux-gnu"
CROSS_NATIVE_TARGETS = dict.fromkeys(
    (HMOS_TARGET, ANDROID_TARGET, *EXPLICIT_TARGETS), (None, "clang")
)


def produced_targets(host):
    """One release job builds each shared package for every host."""
    targets = [
        target
        for target in host_definition(host)["distribution_targets"]
        if (target != HMOS_TARGET or host == HMOS_PRODUCER)
        and (target != ANDROID_TARGET or host == EXPLICIT_PRODUCER)
    ]
    if host == "aarch64-apple-darwin":
        targets.append(WASM_GC)
    if host == EXPLICIT_PRODUCER:
        targets.extend(EXPLICIT_TARGETS)
    return targets


def release_plan(hosts):
    """Map each target to its sole producer in this release."""
    producers = {}
    for host in hosts:
        if host not in HOST_NAMES:
            raise ValueError(f"Unknown release host {host}")
        for target in produced_targets(host):
            if target in producers:
                raise ValueError(
                    f"Duplicate producers for {target}: {producers[target]} and {host}"
                )
            producers[target] = host
    return producers


def ordered_targets(host, targets, *, local=False):
    """Use the same initial selection and ordering in the host archive and index."""
    default = host_definition(host)["default_target"]
    if default not in targets:
        if not local or not targets:
            raise ValueError(f"Missing default target {default} for {host}")
        default = next(iter(targets))
    return [default, *sorted(set(targets) - {default})]


def ios_sdk(target):
    return "iphonesimulator" if TARGETS[target]["env"] == "simulator" else "iphoneos"


LINUX_GNU_TARGETS = tuple(
    name for name in NATIVE_TARGETS if TARGETS[name]["native_environment"] == "LinuxGnu"
)
WINDOWS_TARGETS = tuple(name for name, target in TARGETS.items() if target["os"] == "windows")
_LLVM_MINGW_RESOURCE_TRIPLE_BY_ARCH = {"x86_64": "x86_64-w64-mingw32"}


def llvm_mingw_resource_triple(architecture):
    try:
        return _LLVM_MINGW_RESOURCE_TRIPLE_BY_ARCH[architecture]
    except KeyError as error:
        raise ValueError(
            f"no LLVM-MinGW resource triple for target architecture {architecture!r}"
        ) from error


def linux_compiler_builtins(target):
    """Select the packaged compiler support archive when the libc needs it."""
    definition = TARGETS[target]
    if definition["arch"] == "aarch64" and definition["native_environment"] == "LinuxMusl":
        return "libclang_rt.builtins-aarch64.a"
    return None


def native_configuration(target):
    return {
        key: TARGETS[target][key]
        for key in ("os", "arch", "native_environment", "llvm_triple", "native_rust_target")
    }


def host_definition(rust_target):
    return next(host for host in HOSTS if host["rust_target"] == rust_target)


def native_target_for_host(rust_target):
    matches = [
        name for name, target in TARGETS.items() if target["native_rust_target"] == rust_target
    ]
    if len(matches) != 1:
        raise ValueError(f"host {rust_target!r} does not select exactly one native target")
    name = matches[0]
    return name, native_configuration(name)


def current_host(system=None, machine=None, environment=""):
    system = system or platform.system()
    machine = (machine or platform.machine()).lower()
    return next(
        (
            host
            for host in HOSTS
            if host["system"] == system
            and machine in host["machines"]
            and host["environment"] == environment
        ),
        None,
    )
