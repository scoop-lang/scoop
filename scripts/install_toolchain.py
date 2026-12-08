#!/usr/bin/env python3
"""Build Scoop from this checkout and update the local default toolchain."""

import os
import shutil
import subprocess
import tomllib
from datetime import UTC, datetime
from pathlib import Path

import package_llvm
from build_support import RELEASE_CONFIG, ROOT
from download_support import download_directory
from package_toolchain import argument_parser, build_package
from target_catalog import current_host


def default_toolchain(install_dir):
    try:
        with (install_dir / "settings.toml").open("rb") as source:
            return tomllib.load(source).get("default")
    except FileNotFoundError:
        return None


def install_package(installer, install_dir, args, manifest):
    with manifest.open("rb") as source:
        release = tomllib.load(source)
    command = [installer, "--home", install_dir, "--host", args.host]
    package = [args.version, "--manifest", manifest]
    install = [*command, "toolchain", "install", *package]
    docs_options = ["--skip-docs"] if args.skip_docs else []

    current = default_toolchain(install_dir)
    if current is None:
        target = release["hosts"][args.host]["default-target"]
        if "gui" in release["targets"][target]:
            install += ["--component", "gui"]
        return subprocess.run([*install, *docs_options]).returncode

    return subprocess.run([*command, "update", *package, *docs_options]).returncode


def local_targets(installer, install_dir, host):
    current = default_toolchain(install_dir)
    if not current:
        return [host["default_target"]]
    command = [installer, "--home", install_dir, "--host", host["rust_target"]]
    options = ["list", "--installed", "--toolchain", current]
    targets = {}
    for line in subprocess.check_output([*command, "target", *options], text=True).splitlines():
        targets[line.removesuffix(" (installed)")] = None
    # A source-only target also needs a manifest entry to carry its selection across versions.
    for line in subprocess.check_output([*command, "component", *options], text=True).splitlines():
        if " --target " in line:
            targets[line.rsplit(" --target ", 1)[1].removesuffix(" (installed)")] = None
    return list(targets) or [host["default_target"]]


def local_dependencies(args):
    default_downloads = ROOT.parent / "scoop-dep/downloads"
    if args.download_dir is None and not os.environ.get("SCOOP_DOWNLOAD_DIR"):
        args.download_dir = default_downloads if default_downloads.is_dir() else None
    dependencies = download_directory(args.download_dir).parent
    host = current_host()
    if host is None:
        return
    legacy = dependencies / "build" / f"package-{host['rust_target']}"
    args.work_dir = args.work_dir or dependencies / "build/components"
    suffix = ".exe" if host["system"] == "Windows" else ""
    for prepared in (args.work_dir / "host" / host["rust_target"], legacy):
        llvm = prepared / "llvm/installed"
        if (
            args.llvm_prefix is None
            and (llvm / "bin" / ("llvm-config" + suffix)).is_file()
            and all(tool.is_file() for tool in package_llvm.tool_paths(llvm, host["system"]))
        ):
            args.llvm_prefix = llvm
        lldb = prepared / "lldb/installed"
        if args.debugger_prefix is None and (lldb / "bin" / ("lldb" + suffix)).is_file():
            args.debugger_prefix = lldb
    if args.gn == "gn":
        for folder in ("tools", "gn"):
            gn = dependencies / folder / ("gn" + suffix)
            if gn.is_file():
                args.gn = str(gn)
                break


def main(argv=None):
    default_dir = Path.home() / ".scoop"
    parser = argument_parser(__doc__, include_version=False)
    parser.add_argument(
        "--install-dir", type=Path, default=default_dir, help="Scoop home (defaults to ~/.scoop)"
    )
    parser.add_argument("--skip-docs", action="store_true", help="Skip offline API documentation")
    args = parser.parse_args(argv)
    install_dir = args.install_dir.expanduser().resolve()
    name = "scoop-install.exe" if os.name == "nt" else "scoop-install"
    installer = (
        shutil.which(str(install_dir / "bin" / name))
        or shutil.which(str(default_dir / "bin" / name))
        or shutil.which(name)
    )
    if installer is None:
        parser.error("scoop-install is required in the selected home, ~/.scoop/bin or PATH")

    release = tomllib.loads(RELEASE_CONFIG.read_text(encoding="utf-8"))
    args.version = f"{release['version']}.local.{datetime.now(UTC):%Y%m%d%H%M%S%f}"
    host = current_host()
    if host is None or args.scope != "all":
        parser.error("local installation requires --scope all on a supported build host")
    inherited = local_targets(installer, install_dir, host)
    args.target = list(dict.fromkeys([*inherited, *(args.target or [])]))
    local_dependencies(args)
    manifest = build_package(parser, args)
    return install_package(installer, install_dir, args, manifest)


if __name__ == "__main__":
    raise SystemExit(main())
