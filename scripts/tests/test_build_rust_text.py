"""Exercise Rust tool selection and reuse for the Windows text archive."""

import os
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import build_rust_text
from build_support import ROOT


class RustTextTests(unittest.TestCase):
    def test_windows_build_uses_the_selected_compiler_even_with_rustup_installed(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            suffix = ".exe" if os.name == "nt" else ""
            for name in ("cargo", "rustc", "other-rustc", "rustup"):
                tool = bin_dir / (name + suffix)
                tool.touch()
                tool.chmod(0o755)
            for name in build_rust_text.NOTICE_FILES:
                notice = root / "share/doc/rust" / name
                notice.parent.mkdir(parents=True, exist_ok=True)
                notice.write_text(name)

            source = ROOT / "sysroot/native/text_backend"
            archive = root / "crates.tar"
            with tarfile.open(archive, "w"):
                pass
            args = SimpleNamespace(
                target="x86_64-pc-windows-msvc-ucrt", prefix=root / "installed", cc=None, jobs=1
            )
            build = root / "build"
            build.mkdir()
            cargo = bin_dir / ("cargo" + suffix)

            def query(command, *, text):
                self.assertEqual(Path(command[0]), compiler)
                return {"--version": version, "--print=sysroot": str(root)}[command[1]]

            def compile_archive(command, *, env, check):
                self.assertEqual(Path(command[0]), cargo)
                self.assertEqual(Path(env["RUSTC"]), compiler)
                triple = command[command.index("--target") + 1]
                self.assertEqual(triple, "x86_64-pc-windows-msvc")
                output = Path(env["CARGO_TARGET_DIR"]) / triple / "release/scoop_text_backend.lib"
                output.parent.mkdir(parents=True, exist_ok=True)
                output.write_bytes(compiler.name.encode())

            environment = {"PATH": str(bin_dir), "RUSTC": "", "CARGO_BUILD_RUSTC": ""}
            with (
                patch.dict(os.environ, environment),
                patch.object(
                    build_rust_text.subprocess, "check_output", side_effect=query
                ) as queries,
                patch.object(
                    build_rust_text.subprocess, "run", side_effect=compile_archive
                ) as builds,
            ):
                for name, rustc, cargo_rustc, version in (
                    ("rustc", "", "", "rustc 1.90.0 (test)\n"),
                    ("other-rustc", "", "other-rustc", "rustc 1.95.0 (test)\n"),
                    ("rustc", "rustc", "other-rustc", "rustc 1.90.0 (test)\n"),
                ):
                    compiler = bin_dir / (name + suffix)
                    os.environ.update(RUSTC=rustc, CARGO_BUILD_RUSTC=cargo_rustc)
                    build_rust_text.prepare_locked(args, source, archive, build)
                    self.assertEqual((build / "toolchain.txt").read_text(), version)
                    self.assertEqual(
                        (args.prefix / build_rust_text.LIBRARY).read_bytes(), compiler.name.encode()
                    )
                    self.assertEqual(
                        (args.prefix / "rust-std/MIT.txt").read_text(), "licenses/MIT.txt"
                    )
                    build_rust_text.prepare_locked(args, source, archive, build)
            self.assertEqual(builds.call_count, 3)
            self.assertEqual(queries.call_count, 6)


if __name__ == "__main__":
    unittest.main()
