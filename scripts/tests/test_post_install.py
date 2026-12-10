"""Index documentation shipped by release targets in a manually extracted toolchain."""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[1] / "distribution"
GNU = "x86_64-unknown-linux-gnu"
MUSL = "x86_64-unknown-linux-musl"


class PostInstallTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="scoop install ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "VERSION").write_text("1.2.3\n")
        plan = self.root / "share/scoop/install"
        plan.mkdir(parents=True)
        (plan / "targets.list").write_text(f"{GNU}\n{MUSL}\n")

    def target(self, target):
        lib = self.root / "lib" / target
        lib.mkdir(parents=True)
        (lib / "scoop.core.slib").touch()
        site = self.root / "docs" / target
        site.mkdir(parents=True, exist_ok=True)
        (site / "index.html").write_text("Prebuilt API")

    def index(self, shell, *args):
        script = "post-install.sh" if shell == "sh" else "post-install.ps1"
        shutil.copy2(SCRIPTS / script, self.root / script)
        flags = [] if shell == "sh" else ["-NoProfile", "-File"]
        return subprocess.run(
            [shell, *flags, self.root / script, *args], text=True, capture_output=True
        )

    def exercise(self, shell):
        self.target(GNU)
        # A prebuilt site by itself does not install its target libraries.
        site = self.root / "docs" / MUSL
        site.mkdir(parents=True)
        (site / "index.html").write_text("Prebuilt API")
        result = self.index(shell, "--all-targets")
        self.assertEqual(result.returncode, 0, result.stderr)
        index = self.root / "docs/index.html"
        self.assertIn(GNU, index.read_text(encoding="utf-8-sig"))
        self.assertNotIn(MUSL, index.read_text(encoding="utf-8-sig"))
        result = self.index(shell, "--target", MUSL)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"scoop-1.2.3-target-{MUSL}.tar.xz", result.stderr)
        self.target(MUSL)
        result = self.index(shell, "--target", MUSL)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(MUSL, index.read_text(encoding="utf-8-sig"))
        self.assertEqual((self.root / "docs" / GNU / "index.html").read_text(), "Prebuilt API")

    @unittest.skipIf(os.name == "nt", "POSIX edition")
    def test_posix_index(self):
        self.exercise("sh")

    @unittest.skipUnless(shutil.which("pwsh") or os.name == "nt", "PowerShell unavailable")
    def test_powershell_index(self):
        self.exercise("pwsh" if shutil.which("pwsh") else "powershell")
