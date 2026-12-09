"""Select distributable Scoop and upstream source files for release components."""

import re
import shutil
import tomllib
from pathlib import Path
from urllib.parse import quote

import build_skia_hmos
import build_skia_windows
from build_llvm import VERSION
from build_support import ROOT
from library_sources import LIBRARY_VERSIONS, cone_directories, public_headers, vendor_directory
from target_catalog import TARGETS

COMMON_BASE = (
    "brotli",
    "http-tables",
    "num-bigint",
    "openssl",
    "pcre2",
    "publicsuffix",
    "ryu",
    "text_backend",
    "uriparser",
    "zlib-ng",
    "zstd",
)
BASE_GROUPS = {
    "vendor-base-common": COMMON_BASE,
    "vendor-backtrace": ("libbacktrace",),
    "vendor-uring": ("liburing",),
    "vendor-miniaudio": ("miniaudio",),
}
WINDOWS_SKIA = {f"{name}.tar.xz" for name, _, _ in build_skia_windows.PACKAGES} | {
    "D3D12MemoryAllocator-LICENSE.txt",
    "SPIRV-Cross-LICENSE.txt",
    "zlib-LICENSE.txt",
}
HMOS_SKIA = {f"{name}.tar.xz" for name, _, _ in build_skia_hmos.PACKAGES} | {
    "LICENSE-freetype.txt",
    "LICENSE-freetype-FTL.txt",
    "LICENSE-freetype-GPLv2.txt",
}
GUI_GROUPS = ("vendor-gui-common", "vendor-gui-windows", "vendor-gui-hmos")
GROUPS = (*BASE_GROUPS, *GUI_GROUPS, "vendor-llvm")


def base_vendor(target):
    system = TARGETS[target]["os"]
    groups = ["vendor-base-common"]
    if system != "windows":
        groups.append("vendor-backtrace")
    if system in ("darwin", "windows") or (system == "linux" and TARGETS[target]["env"] == "gnu"):
        groups.append("vendor-miniaudio")
    if system == "linux":
        groups.append("vendor-uring")
    if system in ("linux", "windows"):
        groups.append("vendor-llvm")
    return groups


def gui_vendor(target):
    system = TARGETS[target]["os"]
    groups = ["vendor-gui-common"]
    if system in ("windows", "hmos"):
        groups.append("vendor-gui-" + system)
    return groups


def source_files():
    source = ROOT / "sysroot"
    files = [
        (directory, Path("src") / name) for name, directory in cone_directories(source).items()
    ]
    examples = Path("share/scoop/examples")
    files.append((source / examples, examples))
    files.extend(
        (path, Path("include") / name) for path, name in public_headers(ROOT / "runtime", source)
    )
    return files


def vendor_files(group, args):
    sysroot = ROOT / "sysroot"
    if group in BASE_GROUPS:
        return [
            (vendor_directory(sysroot, name), Path("vendor") / name) for name in BASE_GROUPS[group]
        ]
    if group == "vendor-llvm":
        relative = Path("vendor/llvm-project") / VERSION
        source = ROOT / "sysroot" / relative
        filename = f"llvm-project-{VERSION}.src.tar.xz"
        archive = args.llvm_archive
        if archive is None:
            archive = args.download_dir / filename
            if not archive.is_file():
                archive = source / filename
        files = [(source / name, relative / name) for name in ("README.md", "patches")]
        patch = ROOT / "scripts/patches/lldb-scoop-source-names.patch"
        return [*files, (archive, relative / filename), (patch, relative / "patches" / patch.name)]
    skia = vendor_directory(sysroot, "skia")
    if group == "vendor-gui-windows":
        selected = WINDOWS_SKIA
    elif group == "vendor-gui-hmos":
        selected = HMOS_SKIA
    else:
        selected = {p.name for p in skia.iterdir()} - WINDOWS_SKIA - HMOS_SKIA
    return [(skia / name, Path("vendor/skia") / name) for name in sorted(selected)]


def relocate_markdown_links(root, revision):
    """Keep repository documentation references usable outside the checkout."""
    repository = (
        "https://github.com/scoop-lang/scoop/blob/"
        + quote(revision.removesuffix("+modified"), safe="")
        + "/"
    )
    vendor_urls = {
        "ryu": repository + "sysroot/",
        "libbacktrace": repository + "sysroot/",
        "llvm-project": repository + "sysroot/",
    }
    with LIBRARY_VERSIONS.open("rb") as versions:
        for name, library in tomllib.load(versions).items():
            url = library["repository"].removesuffix(".git") + "/blob/" + library["revision"] + "/"
            for entry in (LIBRARY_VERSIONS.parent / name / "vendor").iterdir():
                if entry.is_dir():
                    vendor_urls[entry.name] = url
    # The release source component installs all Cone directories under src/.
    catalog = root / "share/scoop/examples/catalog.toml"
    text = catalog.read_text(encoding="utf-8")
    catalog.write_text(
        re.sub(r'(source = ")libraries/(?:base|ui)/src/', r"\1src/", text), encoding="utf-8"
    )
    for path in (root / "src").rglob("*.md"):
        prefix = "../" * len(path.relative_to(root).parts)
        text = path.read_text(encoding="utf-8")
        updated = re.sub(
            r"(?<=\]\()" + re.escape(prefix) + r"(?=(?:docs|scripts|tests|tooling)/)",
            repository,
            text,
        )
        vendor_prefix = "../" * (len(path.relative_to(root).parts) - 1)
        updated = re.sub(
            r"(?<=\]\()" + re.escape(vendor_prefix) + r"vendor/([^/)#]+)",
            lambda match: vendor_urls[match[1]] + "vendor/" + match[1],
            updated,
        )
        if updated != text:
            path.write_text(updated, encoding="utf-8")


def source_ignores(directory, names):
    ignored = set(
        shutil.ignore_patterns(
            "target",
            "Cone.lock",
            "*.slib",
            "__pycache__",
            ".DS_Store",
            "Local.xcconfig",
            "project.xcworkspace",
            "xcuserdata",
        )(directory, names)
    )
    # Keep authored Harmony projects, excluding their local SDK state and outputs.
    if "build-profile.json5" in names and "hvigorfile.ts" in names:
        ignored.update(
            set(names)
            & {
                "scoop.local.json",
                "local.properties",
                ".hvigor",
                ".cxx",
                ".scoop",
                "node_modules",
                "oh_modules",
                "build",
                "libs",
            }
        )
    return ignored
