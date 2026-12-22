"""Stage the tools needed by installed Scoop."""

import filecmp
import os
import shutil

from build_support import LLVM_VERSION as VERSION

TOOLS = (
    "clang",
    "clang++",
    "clang-cl",
    "lld",
    "lld-link",
    "ld.lld",
    "wasm-ld",
    "wasm-component-ld",
    "llvm-ar",
    "llvm-ranlib",
    "llvm-readobj",
    "llvm-nm",
    "llvm-objcopy",
    "llvm-strip",
    "llvm-symbolizer",
    "llvm-profdata",
    "dsymutil",
)
WINDOWS_TOOLS = ("llvm-rc", "llvm-windres", "llvm-cvtres")


def tool_paths(prefix, host_system):
    suffix = ".exe" if host_system == "Windows" else ""
    extra = {"Windows": WINDOWS_TOOLS, "Linux": ("llvm-profgen",)}.get(host_system, ())
    for name in (*TOOLS, *extra):
        yield prefix / "bin" / (name + suffix)


def share_file(source, destination, *, windows):
    """Create an alias to an already staged file, within this component only."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists() and source.samefile(destination):
        return
    destination.unlink(missing_ok=True)
    if windows:
        os.link(source, destination)
    else:
        destination.symlink_to(os.path.relpath(source, destination.parent))


def stage(root, prefix, host_system):
    """Select runtime tools and builtin headers, leaving the development SDK intact."""
    windows = host_system == "Windows"
    private = root / "libexec/llvm"
    (private / "bin").mkdir(parents=True)
    native = {}
    for tool in tool_paths(prefix, host_system):
        source = tool.resolve(strict=True)
        destination = private / "bin" / tool.name
        if source in native and not windows:
            share_file(native[source], destination, windows=False)
        else:
            shutil.copy2(source, destination)
            native[source] = destination
    resources = prefix / "lib/clang" / VERSION.split(".")[0]
    shutil.copytree(resources / "include", private / "lib/clang" / resources.name / "include")
    return native


def stage_unwind_headers(root, source):
    """Share LLVM's public unwind declarations between target link probes."""
    destination = root / "libexec/scoop/include/unwind"
    destination.mkdir(parents=True)
    for path in (source / "share/libunwind/include").iterdir():
        if path.is_file() and path.suffix == ".h":
            shutil.copy2(path, destination / path.name)


def share_windows_aliases(root, public_tools):
    """Share known executable/resource aliases after staging all loader dependencies."""
    llvm = root / "libexec/llvm/bin"
    groups = [
        [llvm / (name + ".exe") for name in names]
        for names in (
            ("clang", "clang++", "clang-cl"),
            ("lld", "lld-link", "ld.lld", "wasm-ld"),
            ("llvm-ar", "llvm-ranlib"),
            ("llvm-objcopy", "llvm-strip"),
        )
    ]
    groups += [
        [llvm / (name + ".exe"), root / "bin" / ("scoop-" + name + ".exe")] for name in public_tools
    ]
    private = root / "libexec/lldb"
    groups += [
        [root / "bin/scoop-lldb.exe", root / "bin/scoop-lldb-dap.exe"],
        [private / "bin/lldb-argdumper.exe", *private.glob("python/**/lldb-argdumper.exe")],
        [*private.rglob("liblldb.dll"), *private.glob("python/**/_lldb*.pyd")],
    ]
    for paths in groups:
        remaining = list(paths)
        while remaining:
            source = remaining.pop(0)
            for destination in remaining[:]:
                if filecmp.cmp(source, destination, shallow=False):
                    share_file(source, destination, windows=True)
                    remaining.remove(destination)
