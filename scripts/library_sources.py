"""Authoritative development sources for the Scoop system, base and UI libraries."""

import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SYSROOT = ROOT / "sysroot"
BASE = SYSROOT / "libraries/base"
UI = SYSROOT / "libraries/ui"
LIBRARY_VERSIONS = SYSROOT / "libraries/versions.toml"
LIBRARY_REPOSITORIES = tomllib.loads(LIBRARY_VERSIONS.read_text(encoding="utf-8"))
BUNDLED_CONES = LIBRARY_REPOSITORIES.pop("bundled_cones")
PLATFORM_HEADERS = (
    "directory_owner.h",
    "file_handles.h",
    "files.h",
    "os_strings.h",
    "path_strings.h",
    "paths.h",
    "process_native.h",
    "pty.h",
    "random.h",
    "socket_native.h",
    "tty/terminal.h",
    "windows_api.h",
)


def cone_directories(sysroot=SYSROOT):
    """A packaged source sysroot is flat. Development uses the pinned source checkouts."""
    roots = (sysroot,)
    if sysroot.resolve() == SYSROOT:
        roots = (sysroot, BASE, UI)
    cones = {}
    for root in roots:
        source = root / "src"
        if root in (BASE, UI) and not source.is_dir():
            raise ValueError(f"missing {source}: run python3 scripts/checkout_libraries.py")
        for manifest in sorted(source.glob("*/Cone.toml")):
            directory = manifest.parent
            if directory.name in cones:
                raise ValueError(
                    f"duplicate Cone directory {directory.name}: {cones[directory.name]} and {directory}"
                )
            cones[directory.name] = directory
    return cones


def vendor_directory(sysroot, name):
    if sysroot.resolve() != SYSROOT or name in ("llvm-project", "libbacktrace", "ryu"):
        return sysroot / "vendor" / name
    root = UI if name == "skia" else BASE
    return root / "vendor" / name


def public_headers(runtime_root, source_sysroot):
    """Yield each SDK header's source and its installed path below include/."""
    for name in ("scoop_rt.h", "scoop_runtime_metadata_v1.h", "scoop_app.h"):
        yield runtime_root / "include" / name, Path(name)
    root = BASE if source_sysroot.resolve() == SYSROOT else source_sysroot
    platform = root / "src/scoop.platform/native"
    for name in PLATFORM_HEADERS:
        yield platform / name, Path("scoop/platform") / name
