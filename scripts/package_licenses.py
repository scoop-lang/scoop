"""Collect the licenses of the components in a manually assembled toolchain."""

import json
import shutil
import subprocess
from pathlib import Path

from build_skia import DISTRIBUTION_TARGETS as SKIA_TARGETS
from library_sources import cone_directories, vendor_directory
from package_sources import BASE_GROUPS, HMOS_SKIA, WINDOWS_SKIA, base_vendor
from prepare_gtk import NOTICE_DIRECTORY as GTK_NOTICE_DIRECTORY
from prepare_tray import NOTICE_DIRECTORY as TRAY_NOTICE_DIRECTORY
from target_catalog import (
    HMOS_TARGET,
    IOS_TARGETS,
    LINUX_GNU_TARGETS,
    TARGETS,
    host_definition,
    linux_compiler_builtins,
    llvm_mingw_resource_triple,
)


def llvm_mingw_license_root(prefix, architecture):
    return prefix / llvm_mingw_resource_triple(architecture) / "share/mingw32"


def license_files(directory):
    return sorted(
        path
        for path in directory.iterdir()
        if path.is_file()
        and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE"))
    )


class Collector:
    """Write one component's license table and documents under share/licenses."""

    def __init__(self, root, component=None, *, destination=None):
        self.destination = destination if destination is not None else root / "share/licenses"
        if component is not None:
            self.destination /= component
        self.destination.mkdir(parents=True, exist_ok=True)
        self.rows = [
            "# Included component licenses",
            "",
            "| Component | Declared license | Documents |",
            "| --- | --- | --- |",
        ]

    def add(self, name, license_name, paths):
        folder = self.destination / name
        folder.mkdir()
        documents = []
        for path in paths:
            shutil.copy2(path, folder / path.name)
            documents.append(f"[{path.name}]({name}/{path.name})")
        self.rows.append(
            f"| {name} | {license_name or 'Not declared'} | {', '.join(documents) or 'No separate document found'} |"
        )

    def finish(self):
        (self.destination / "README.md").write_text("\n".join(self.rows) + "\n")


def collect_bin(root, repository, host):
    """Licenses of Scoop itself and the Rust dependencies of the host commands."""
    collector = Collector(root)
    own = license_files(repository)
    collector.add(
        "Scoop", "See project license" if own else "Not yet selected by the maintainer", own
    )
    packages = {}
    dependencies = {}
    workspaces = [
        repository,
        repository / "tooling/scoop-example",
        repository / "tooling/scoop-bundle",
        repository / "tooling/scoop-hmos",
    ]
    if host_definition(host)["system"] == "Darwin":
        workspaces.append(repository / "tooling/scoop-ios")
    for workspace in workspaces:
        metadata = json.loads(
            subprocess.check_output(
                [
                    "cargo",
                    "metadata",
                    "--locked",
                    "--format-version",
                    "1",
                    "--filter-platform",
                    host,
                ],
                cwd=workspace,
            )
        )
        packages.update((package["id"], package) for package in metadata["packages"])
        for node in metadata["resolve"]["nodes"]:
            # Shared crates may enable different features in the Cargo projects.
            dependencies.setdefault(node["id"], []).extend(node["deps"])
    queue = [
        package["id"]
        for package in packages.values()
        if package["name"]
        in {
            "scoop",
            "scoopc",
            "scoop-api",
            "scoop-linker",
            "scoop-generators",
            "scoop-lsp",
            "scoop-pm",
            "scoop-pgo",
            "scoop-example",
            "scoop-bundle",
            "scoop-ios",
            "scoop-hmos",
        }
    ]
    visited = set()
    while queue:
        identity = queue.pop()
        if identity in visited:
            continue
        visited.add(identity)
        package = packages[identity]
        if package["source"] is not None:
            directory = Path(package["manifest_path"]).parent
            paths = license_files(directory)
            if package["license_file"]:
                explicit = directory / package["license_file"]
                if explicit not in paths:
                    paths.append(explicit)
            collector.add(f"{package['name']}-{package['version']}", package["license"], paths)
        queue.extend(
            dependency["pkg"]
            for dependency in dependencies[identity]
            if any(kind["kind"] != "dev" for kind in dependency["dep_kinds"])
        )
    collector.finish()


def collect_profiling(root, license_path, target):
    """The optional target component contains LLVM's profile runtime."""
    collector = Collector(root, "profiling-" + target)
    collector.add("compiler-rt", "Apache-2.0 WITH LLVM-exception", [license_path])
    collector.finish()


def collect_llvm(root, source, host, native, python_license=None):
    """Licenses of the LLVM/LLDB toolchain package, including its Python runtime."""
    collector = Collector(root, "llvm")
    collector.add("LLVM", "Apache-2.0 WITH LLVM-exception", [source / "llvm/LICENSE.TXT"])
    if host_definition(host)["system"] == "Windows":
        for component in ("libcxx", "libcxxabi", "libunwind", "compiler-rt"):
            collector.add(component, "See included documents", [source / component / "LICENSE.TXT"])
    elif (root / "libexec/scoop/include/unwind").is_dir():
        collector.add(
            "libunwind", "Apache-2.0 WITH LLVM-exception", [source / "libunwind/LICENSE.TXT"]
        )
    if python_license is not None:
        collector.add("Python", "PSF-2.0 and included notices", [python_license])
    if any(path.name.startswith(("libstdc++", "libgcc_s")) for path in native):
        paths = [
            path
            for path in (
                Path("/usr/share/doc/libstdc++6/copyright"),
                Path("/usr/share/doc/libgcc-s1/copyright"),
            )
            if path.is_file()
        ]
        # Debian copyright files cover the GCC runtime and its Runtime Library Exception.
        collector.add("GCC-runtime", "GPL with GCC Runtime Library Exception", paths[:1])
    collector.finish()


TEXT_COMPONENTS = (
    ("Unicode-18.0.0", "unicode"),
    ("WHATWG-Encoding", "encoding"),
    ("Punycode-idna-1.1.0", "punycode"),
    ("ICU4X-Segmenter-2.4.0", "segmenter"),
    ("ICU4X-Segmenter-Data-2.4.0", "segmenter/data"),
    ("ICU4X-Collections-2.4.0", "segmenter/collections"),
    ("ZeroTrie-0.2.5", "segmenter/zerotrie"),
    ("unicode-width-0.2.3", "width"),
    ("UTS46-18.0.0", "idna"),
)


def text_license_sources(vendor):
    return [(name, license_files(vendor / directory)) for name, directory in TEXT_COMPONENTS]


def collect_base_libraries(root, sysroot, target, *, source=None):
    """Ship notices for the libraries actually distributed for this target."""
    source = source or sysroot
    cones = cone_directories(source)
    collector = Collector(root, "lib-base-" + target)
    markdown = cones["scoop.markdown"]
    collector.add("Scoop-Markdown", "MIT OR Apache-2.0", license_files(markdown))
    for name, license_name, filename in (
        ("CommonMark-JS", "BSD-2-Clause and included notices", "commonmark-js.txt"),
        ("WHATWG-HTML", "BSD-3-Clause and included notices", "whatwg-html.txt"),
        ("Turndown", "MIT", "turndown.txt"),
    ):
        collector.add(name, license_name, [markdown / "licenses" / filename])
    for group in base_vendor(target):
        for name in BASE_GROUPS.get(group, ()):
            directory = vendor_directory(source, name)
            if name == "liburing":
                directory /= "2.15"
            if name == "text_backend":
                for component, paths in text_license_sources(directory):
                    collector.add(component, "See included documents", paths)
            else:
                collector.add(name, "See included documents", license_files(directory))
    if TARGETS[target]["os"] in ("linux", "windows"):
        collector.add(
            "libunwind",
            "Apache-2.0 WITH LLVM-exception",
            [sysroot / "lib" / target / "unwind/share/libunwind/LICENSE.TXT"],
        )
    if linux_compiler_builtins(target):
        collector.add(
            "compiler-rt",
            "Apache-2.0 WITH LLVM-exception",
            [sysroot / "lib" / target / "unwind/share/compiler-rt/LICENSE.TXT"],
        )
    if target in IOS_TARGETS:
        for name in ("scoop.terminal", "scoop.readline"):
            collector.add(name, "See included documents", license_files(cones[name]))
    collector.finish()


def collect_hmos_native(root, sysroot):
    collector = Collector(root, "native-" + HMOS_TARGET)
    native = sysroot / "lib" / HMOS_TARGET / "native"
    collector.add("OHOS-SDK", "See included documents", [native / "NOTICE.txt"])
    collector.add("LLVM", "See included documents", [native / "llvm/NOTICE"])
    collector.finish()


def collect_mingw(root, prefix, component, architecture, *, destination=None):
    collector = Collector(root, component if destination is None else None, destination=destination)
    collector.add(
        "LLVM-MinGW",
        "See included documents",
        [
            prefix / "LICENSE.TXT",
            *license_files(llvm_mingw_license_root(prefix, architecture)),
        ],
    )
    collector.finish()


def skia_notices(directory, target):
    files = license_files(directory)
    if target != HMOS_TARGET:
        files = [path for path in files if path.name not in HMOS_SKIA]
    if TARGETS[target]["os"] == "windows":
        files.extend(
            directory / name
            for name in sorted(WINDOWS_SKIA)
            if "LICENSE" in name and (directory / name).is_file()
        )
    return files


def collect_gui_libraries(root, sysroot, target, *, source=None):
    """Licenses of one target's GUI package native components."""
    source = source or sysroot
    cones = cone_directories(source)
    collector = Collector(root, "lib-gui-" + target)
    if target in SKIA_TARGETS:
        collector.add(
            "Skia", "See included documents", skia_notices(vendor_directory(source, "skia"), target)
        )
        collector.add(
            "Lucide",
            "ISC and included MIT notices",
            license_files(cones["scoop.icons.lucide"]),
        )
        markdown = cones["scoop.ui.markdown"]
        collector.add("Scoop-UI-Markdown", "MIT OR Apache-2.0", license_files(markdown))
        collector.add("Prism", "MIT", [markdown / "licenses/prism.txt"])
    if target in LINUX_GNU_TARGETS:
        for directory in sorted((sysroot / "lib" / target / GTK_NOTICE_DIRECTORY).iterdir()):
            collector.add(
                "GTK-" + directory.name, "See included documents", license_files(directory)
            )
        for directory in sorted((sysroot / "lib" / target / TRAY_NOTICE_DIRECTORY).iterdir()):
            collector.add(
                "Tray-" + directory.name, "See included documents", license_files(directory)
            )
    collector.finish()
