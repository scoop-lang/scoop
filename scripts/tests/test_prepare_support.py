"""Exercise the support archive boundary with real files and staged sysroots."""

import io
import os
import sys
import tarfile
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import build_host
import build_target
import package_toolchain
import prepare_support
from target_catalog import PROFILING_TARGETS, TARGETS, linux_compiler_builtins

MAC = "aarch64-apple-darwin"
MUSL = "aarch64-unknown-linux-musl"
WINDOWS = "x86_64-pc-windows-gnullvm"


def write_package(path, files):
    with tarfile.open(path, "w:xz", preset=0) as archive:
        for name, data in files.items():
            info = tarfile.TarInfo(name)
            info.mode = 0o755 if name.startswith("bin/") else 0o644
            info.size = len(data)
            archive.addfile(info, io.BytesIO(data))


class SupportTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(
            self.enterContext(tempfile.TemporaryDirectory(prefix="support "))
        ).resolve()
        self.args = Namespace(
            host=MAC,
            support_dir=self.root,
            work_dir=self.root / "work",
            download_dir=self.root / "downloads",
        )
        self.enterContext(
            patch.object(prepare_support, "fetch", side_effect=AssertionError("offline"))
        )

    def test_host_sdks_are_independent_and_keep_executable_modes(self):
        for host in (MAC, WINDOWS):
            self.args.host = host
            suffix = ".exe" if host == WINDOWS else ""
            llvm = "bin/llvm-config" + suffix
            path = self.root / f"llvm-{host}.tar.xz"
            write_package(
                path,
                {
                    llvm: b"compiler",
                    "include/llvm-c/Core.h": b"api",
                    "share/licenses/llvm/LICENSE.TXT": b"license",
                    "share/libunwind/include/unwind.h": b"header",
                },
            )
            prefix = prepare_support.prepare(self.args, "llvm")
            self.assertTrue(os.access(prefix / llvm, os.X_OK))
            with self.assertRaises(FileNotFoundError):
                prepare_support.prepare(self.args, "lldb")
            write_package(
                self.root / f"lldb-{host}.tar.xz",
                {
                    "bin/lldb" + suffix: b"debugger",
                    "bin/lldb-dap" + suffix: b"adapter",
                    "python-version.txt": b"3.13",
                    "share/licenses/lldb/LICENSE.TXT": b"license",
                },
            )
            debugger = prepare_support.prepare(self.args, "lldb")
            self.assertEqual(debugger, prefix.parent / "lldb")
            self.assertEqual((prefix / llvm).read_bytes(), b"compiler")

    def test_all_target_combinations_use_their_own_libraries_and_licenses(self):
        for target, facts in TARGETS.items():
            with self.subTest(target=target):
                files = {}
                if facts["exception_model"] == "Explicit":
                    self.assertNotIn(target, prepare_support.RUNTIME_TARGETS)
                    continue
                if facts["os"] in ("linux", "windows"):
                    files.update(
                        {
                            "unwind/include/unwind.h": b"headers",
                            "unwind/lib/libunwind.a": target.encode(),
                            "unwind/share/libunwind/LICENSE.TXT": b"unwind",
                        }
                    )
                if target == MUSL:
                    files.update(
                        {
                            "unwind/lib/libclang_rt.builtins-aarch64.a": b"builtins",
                            "unwind/share/compiler-rt/LICENSE.TXT": b"builtins",
                        }
                    )
                if target in PROFILING_TARGETS:
                    files.update({"profile/profile.a": b"pgo", "profile/LICENSE.TXT": b"profile"})
                if not files:
                    self.assertNotIn(target, prepare_support.RUNTIME_TARGETS)
                    continue
                write_package(self.root / f"target-{target}.tar.xz", files)
                prefix = prepare_support.prepare(self.args, "target", target)
                for name, data in files.items():
                    self.assertEqual((prefix / name).read_bytes(), data)

    def test_host_tracks_embedded_wasm_scripts(self):
        args = package_toolchain.argument_parser().parse_args(
            ["--llvm-prefix", str(self.root), "--debugger-prefix", str(self.root)]
        )
        args.host, args.version, args.revision = MAC, "1", "test"
        inputs = build_host.host_inputs(args, {}, None)
        scripts = build_host.ROOT / "runtime/wasm"
        files = {Path(name).name for name, *_ in inputs["files"] if Path(name).parent == scripts}
        for script in ("host.mjs", "node.mjs", "test.mjs"):
            self.assertIn(script, files)

    def test_incompatible_debugger_python_is_reported_before_cargo(self):
        args = package_toolchain.argument_parser().parse_args(
            ["--llvm-prefix", str(self.root), "--debugger-prefix", str(self.root)]
        )
        args.host, args.work_dir = MAC, self.args.work_dir
        args.version, args.revision = "1", "test"
        (self.root / "python-version.txt").write_text("3.13\n")
        with self.assertRaisesRegex(ValueError, "LLDB requires Python 3.13, found 3.12"):
            build_host.build_locked(
                args, {"macos_host_minimum": "27.0.1"}, args.work_dir, {"version": "3.12"}
            )

    def test_updated_archive_replaces_a_prefix_only_after_success(self):
        path = self.root / f"target-{MAC}.tar.xz"
        notice = {"profile/LICENSE.TXT": b"license"}
        write_package(path, {**notice, "profile/profile.a": b"one"})
        profile = prepare_support.prepare(self.args, "target", MAC) / "profile/profile.a"
        write_package(path, notice)
        with self.assertRaisesRegex(ValueError, "profile/profile.a"):
            prepare_support.prepare(self.args, "target", MAC)
        self.assertEqual(profile.read_bytes(), b"one")
        write_package(path, {**notice, "profile/profile.a": b"replacement"})
        prepare_support.prepare(self.args, "target", MAC)
        self.assertEqual(profile.read_bytes(), b"replacement")

    def test_linux_target_native_stages_prebuilt_unwind_without_build_tools(self):
        filename = linux_compiler_builtins(MUSL)
        write_package(
            self.root / f"target-{MUSL}.tar.xz",
            {
                "unwind/include/unwind.h": b"headers",
                "unwind/lib/libunwind.a": b"archive",
                "unwind/lib/" + filename: b"builtins",
                "unwind/share/libunwind/LICENSE.TXT": b"notice",
                "unwind/share/compiler-rt/LICENSE.TXT": b"compiler-rt",
            },
        )
        args = package_toolchain.argument_parser().parse_args(["--support-dir", str(self.root)])
        args.host, args.work_dir, args.sysroot = MAC, self.args.work_dir, self.root / "sysroot"
        with patch("release_build.script", side_effect=AssertionError("unexpected build")):
            sysroot = build_target.build(args, MUSL, "target-native")
            unwind = sysroot / "lib" / MUSL / "unwind"
            archive = unwind / "lib/libunwind.a"
            self.assertEqual(archive.read_bytes(), b"archive")
            self.assertEqual((unwind / "lib" / filename).read_bytes(), b"builtins")
            changed = archive.stat().st_mtime_ns
            with patch.object(tarfile, "open", side_effect=AssertionError("archive reopened")):
                build_target.build(args, MUSL, "target-native")
            self.assertEqual(archive.stat().st_mtime_ns, changed)
