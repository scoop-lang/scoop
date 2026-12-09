"""Collect the licenses of the components in a manually assembled toolchain."""

import json
import shutil
import subprocess
from pathlib import Path

from library_sources import BASE, UI
from target_catalog import HMOS_TARGET, host_definition, llvm_mingw_resource_triple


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
    for name, directory in (("scoop-base-cones-examples", BASE), ("scoop-ui-examples", UI)):
        collector.add(name, "MIT OR Apache-2.0", license_files(directory))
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
