import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import install_toolchain
import package_manifest


class LocalDependenciesTests(unittest.TestCase):
    def setUp(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.dependencies = work / "scoop-dep"
        self.prepared = self.dependencies / "build/package-aarch64-apple-darwin"
        self.prepared.mkdir(parents=True)
        self.enterContext(patch.object(install_toolchain, "ROOT", work / "scoop"))
        self.enterContext(patch.dict(os.environ, {}, clear=True))

    def arguments(self, *extra):
        return install_toolchain.argument_parser(include_version=False).parse_args(
            [
                "--download-dir",
                str(self.dependencies / "downloads"),
                "--work-dir",
                str(self.prepared),
                *extra,
            ]
        )

    def test_preserves_cargo_configuration(self):
        for environment in (
            {},
            {
                "CARGO_HOME": str(self.dependencies / "custom-cargo"),
                "CARGO_NET_OFFLINE": "false",
            },
        ):
            with self.subTest(environment=environment), patch.dict(os.environ, environment):
                before = os.environ.copy()
                install_toolchain.local_dependencies(self.arguments())

                self.assertEqual(os.environ.copy(), before)

    def test_missing_resources_use_normal_package_preparation(self):
        args = self.arguments()

        install_toolchain.local_dependencies(args)

        self.assertIsNone(args.support_dir)
        self.assertIsNone(args.llvm_prefix)
        self.assertIsNone(args.debugger_prefix)

    def test_explicit_support_archives_and_prefixes_are_preserved(self):
        args = self.arguments(
            "--support-dir", "archives", "--llvm-prefix", "sdk", "--debugger-prefix", "debugger"
        )
        install_toolchain.local_dependencies(args)
        self.assertEqual(args.support_dir, Path("archives"))
        self.assertEqual(args.llvm_prefix, Path("sdk"))
        self.assertEqual(args.debugger_prefix, Path("debugger"))

    def test_local_archive_directory_can_be_selected_for_all_commands(self):
        local = self.dependencies / "local archives"
        with patch.dict(os.environ, SCOOP_SUPPORT_DIR=str(local)):
            self.assertEqual(self.arguments().support_dir, local)
            self.assertEqual(self.arguments("--support-dir", "other").support_dir, Path("other"))


class InstallToolchainTests(unittest.TestCase):
    def setUp(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.home = work / "user home"
        self.default_dir = self.home / ".scoop"
        name = "scoopup.exe" if os.name == "nt" else "scoopup"
        self.installer = self.default_dir / "bin" / name
        self.installer.parent.mkdir(parents=True)
        self.installer.touch()
        self.installer.chmod(0o755)
        self.manifest = work / "dist" / "manifest.toml"
        self.host = "aarch64-apple-darwin"
        self.targets = {self.host: {"target": f"target-{self.host}"}}
        self.enterContext(patch.object(Path, "home", return_value=self.home))
        self.enterContext(patch.object(install_toolchain, "local_dependencies"))
        self.enterContext(
            patch.object(
                install_toolchain,
                "current_host",
                side_effect=lambda: {"rust_target": self.host, "default_target": self.host},
            )
        )
        self.query = self.enterContext(patch.object(install_toolchain.subprocess, "check_output"))
        self.build = self.enterContext(
            patch.object(install_toolchain, "build_package", side_effect=self.build_package)
        )
        self.run_installer = self.enterContext(patch.object(install_toolchain.subprocess, "run"))
        self.run_installer.return_value.returncode = 0

    def build_package(self, parser, args):
        args.host = self.host
        package_manifest.write(
            self.manifest,
            {"hosts": {self.host: {"default-target": self.host}}, "targets": self.targets},
        )
        return self.manifest

    def command(self, *arguments, home=None):
        return [
            str(self.installer),
            "--home",
            home or self.default_dir,
            "--host",
            self.host,
            *arguments,
        ]

    def test_missing_scoopup_is_reported_before_building(self):
        with (
            patch.object(install_toolchain.shutil, "which", return_value=None),
            patch("sys.stderr", new_callable=io.StringIO) as error,
            self.assertRaises(SystemExit),
        ):
            install_toolchain.main([])
        self.assertIn(f"cannot find {self.installer.name} in <install-dir>/bin", error.getvalue())
        self.build.assert_not_called()

    def test_updates_existing_default_in_default_directory(self):
        (self.default_dir / "settings.toml").write_text('default = "old"\n', encoding="utf-8")
        target = "x86_64-apple-darwin"
        self.targets[target] = {"target": f"target-{target}"}
        self.query.side_effect = [
            target + " (installed)\n",
            "vendor-base --target aarch64-apple-ios (installed)\n",
        ]
        self.assertEqual(install_toolchain.main(["--jobs", "2"]), 0)
        args = self.build.call_args.args[1]
        self.assertEqual(args.target, [target, "aarch64-apple-ios"])
        self.assertEqual(args.jobs, 2)
        self.run_installer.assert_called_once_with(
            self.command("update", args.version, "--manifest", self.manifest)
        )

    def test_installs_into_an_empty_custom_directory(self):
        custom_dir = self.home / "custom installation"
        self.run_installer.return_value.returncode = 1

        self.assertEqual(
            install_toolchain.main(["--install-dir", str(custom_dir), "--skip-docs"]), 1
        )

        args = self.build.call_args.args[1]
        self.run_installer.assert_called_once_with(
            self.command(
                "toolchain",
                "install",
                args.version,
                "--manifest",
                self.manifest,
                "--skip-docs",
                home=custom_dir,
            )
        )

    def test_installs_the_default_target(self):

        self.assertEqual(install_toolchain.main([]), 0)

        version = self.build.call_args.args[1].version
        self.run_installer.assert_called_once_with(
            self.command("toolchain", "install", version, "--manifest", self.manifest)
        )

    def test_inherited_foreign_target_requires_a_prepared_sysroot(self):
        (self.default_dir / "settings.toml").write_text('default = "old"\n', encoding="utf-8")
        foreign = "x86_64-w64-windows-llvm-mingw-ucrt"
        self.query.side_effect = [f"{self.host}\n{foreign}\n", ""] * 2
        with patch("sys.stderr", new_callable=io.StringIO) as error, self.assertRaises(SystemExit):
            install_toolchain.main([])
        self.assertIn(foreign, error.getvalue())
        self.assertIn("--prepared-sysroot", error.getvalue())
        self.run_installer.assert_not_called()
        self.build.assert_not_called()
        self.assertEqual(install_toolchain.main(["--prepared-sysroot", "all-targets"]), 0)
        self.assertEqual(self.build.call_args.args[1].target, [self.host, foreign])

    def test_failed_build_does_not_call_installer(self):
        self.build.side_effect = subprocess.CalledProcessError(1, ["cargo", "build"])

        with self.assertRaises(subprocess.CalledProcessError):
            install_toolchain.main([])

        self.run_installer.assert_not_called()
