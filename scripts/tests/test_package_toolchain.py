"""Exercise isolated release build parts and independently published archives."""

import os
import shutil
import sys
import tarfile
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import build_target
import package_component
import package_toolchain
import release_build
from package_component import archive
from package_sources import source_ignores


class ComponentArchiveTests(unittest.TestCase):
    def test_harmony_source_package_keeps_author_files_without_local_outputs(self):
        with tempfile.TemporaryDirectory() as temporary:
            source = Path(temporary) / "source"
            for module in ("hmos", "hmos/entry"):
                path = source / module
                path.mkdir(parents=True)
                for name in ("build-profile.json5", "hvigorfile.ts", "scoop.local.json"):
                    (path / name).write_text(name)
                for name in ("build", "libs", ".hvigor", ".cxx", ".scoop", "oh_modules"):
                    (path / name).mkdir()
                    (path / name / "output").write_text("local output")
            page = source / "hmos/entry/src/Index.ets"
            page.parent.mkdir()
            page.write_text("authored page")
            destination = Path(temporary) / "installed"
            shutil.copytree(source, destination, ignore=source_ignores)
            self.assertEqual((destination / page.relative_to(source)).read_text(), "authored page")
            self.assertEqual(
                {
                    p.relative_to(destination).as_posix()
                    for p in destination.rglob("*")
                    if p.is_file()
                },
                {
                    "hmos/build-profile.json5",
                    "hmos/hvigorfile.ts",
                    "hmos/entry/build-profile.json5",
                    "hmos/entry/hvigorfile.ts",
                    "hmos/entry/src/Index.ets",
                },
            )

    def test_host_and_shared_tools_have_independent_archives_and_hot_reuse(self):
        with tempfile.TemporaryDirectory() as temporary:
            args = package_toolchain.argument_parser().parse_args(
                [
                    "--work-dir",
                    temporary,
                    "--output-dir",
                    temporary,
                    "--version",
                    "1",
                    "--revision",
                    "abc",
                ]
            )
            release = release_build.configure(args)
            host = "aarch64-apple-darwin"
            args.host = host
            sources = {
                release_build.host_work(args) / "root/bin/scoop": b"driver",
                args.work_dir / "tools/root/tooling/extension.vsix": b"extension",
            }
            for path, content in sources.items():
                path.parent.mkdir(parents=True)
                path.write_bytes(content)
            for name, expected in (("bin", "./bin/scoop"), ("tools", "./tooling/extension.vsix")):
                fragment = package_component.publish(args, release, name)
                entry = next(iter(tomllib.loads(fragment.read_text())["archives"].values()))
                archive_path = fragment.parent / entry["path"]
                with tarfile.open(archive_path) as package:
                    self.assertEqual([m.name for m in package if m.isfile()], [expected])
                with patch.object(
                    package_component, "archive", side_effect=AssertionError("repacked")
                ):
                    self.assertEqual(package_component.publish(args, release, name), fragment)

    def test_gui_preparation_runs_only_the_gui_cones(self):
        args = package_toolchain.argument_parser().parse_args(
            ["--version", "1", "--revision", "abc"]
        )
        with tempfile.TemporaryDirectory() as temporary:
            args.work_dir = Path(temporary)
            release_build.configure(args)
            target = "aarch64-apple-darwin"
            args.host = target
            driver = (
                release_build.host_work(args)
                / "root/bin"
                / ("sco.exe" if os.name == "nt" else "scoop")
            )
            driver.parent.mkdir(parents=True)
            driver.touch()
            lib = release_build.target_work(args, target) / "sysroot/lib" / target
            lib.mkdir(parents=True)
            (lib / "scoop.core.slib").touch()
            with patch.object(release_build, "script") as run:
                build_target.build(args, target, "gui")
                self.assertEqual(run.call_count, 1)
                self.assertEqual(run.call_args.args[0], "prepare_sysroot.py")
                self.assertIn("gui", run.call_args.args[1])
            with self.assertRaisesRegex(ValueError, "base libraries only"):
                build_target.build(args, "x86_64-unknown-linux-musl", "gui")

    def test_profiling_component_contains_both_library_sets_and_target_runtime(self):
        with tempfile.TemporaryDirectory() as temporary:
            args = package_toolchain.argument_parser().parse_args(
                [
                    "--version",
                    "1",
                    "--revision",
                    "abc",
                    "--work-dir",
                    temporary,
                    "--output-dir",
                    temporary,
                    "--prepared-sysroot",
                    temporary,
                ]
            )
            release = release_build.configure(args)
            for target, archive in (
                ("aarch64-apple-darwin", "runtime.a"),
                ("x86_64-pc-windows-msvc-ucrt", "runtime.lib"),
            ):
                lib = Path("lib") / target / "profiling"
                files = set()
                for cone in ("scoop.core", "scoop.window"):
                    files.update(
                        (
                            f"instrumented/{cone}.slib",
                            f"instrumented/{cone}.slib.profile.json",
                            f"release/{cone}.slib",
                        )
                    )
                for variant in (
                    "runtime",
                    "runtime-stress",
                    "runtime-startup-stats",
                    "runtime-stress-startup-stats",
                ):
                    files.update(
                        f"{variant}/{name}" for name in (archive, "index.cbor", "profile.a")
                    )
                for name in [*files, "compiler-rt/LICENSE.TXT"]:
                    path = args.prepared_sysroot / lib / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(name, encoding="utf-8")
                with patch.object(
                    package_component,
                    "cone_groups",
                    return_value=(["scoop.core"], ["scoop.window"]),
                ):
                    fragment = package_component.publish(args, release, "lib-profiling", target)
                asset = tomllib.loads(fragment.read_text())["archives"]["lib-profiling-" + target]
                with tarfile.open(fragment.parent / asset["path"]) as package:
                    paths = {
                        member.name.removeprefix("./") for member in package if member.isfile()
                    }
                self.assertEqual(
                    {path for path in paths if path.startswith("lib/")},
                    {(lib / name).as_posix() for name in files},
                )
                self.assertIn(f"share/licenses/profiling-{target}/compiler-rt/LICENSE.TXT", paths)

    def test_extract_directly_into_installation_root(self):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            source = work / "scoop-1.2.3-bin-host"
            files = {
                "VERSION": "1.2.3\nrevision: abc123\nhost: aarch64-apple-darwin\n",
                "bin/scoop": "#!/bin/sh\nexit 0\n",
                "src/scoop.core/Cone.toml": "library source manifest",
                "tooling/scoop-language-support-0.1.0.vsix": "extension",
            }
            for relative, content in files.items():
                path = source / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)
            (source / "bin/scoop").chmod(0o755)
            destination = work / "toolchain.tar.xz"
            archive(source, destination)
            installed = work / "installed home/.scoop"
            with tarfile.open(destination) as package:
                package.extractall(installed, filter="data")
            for relative, content in files.items():
                self.assertEqual((installed / relative).read_text(), content)
            if os.name != "nt":
                self.assertTrue((installed / "bin/scoop").stat().st_mode & 0o111)
            self.assertFalse((installed / source.name).exists())

    def test_failed_archive_keeps_previous_package(self):
        with tempfile.TemporaryDirectory() as temporary:
            work = Path(temporary)
            source = work / "installation"
            source.mkdir()
            destination = work / "toolchain.tar.xz"
            destination.write_bytes(b"previous package")
            with (
                patch.object(tarfile.TarFile, "add", side_effect=OSError("copy failed")),
                self.assertRaisesRegex(OSError, "copy failed"),
            ):
                archive(source, destination)
            self.assertEqual(destination.read_bytes(), b"previous package")
            self.assertFalse(work.joinpath("toolchain.tar.xz.new").exists())


if __name__ == "__main__":
    unittest.main()
