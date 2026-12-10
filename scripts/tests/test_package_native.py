"""Exercise the macOS host packager with real universal Mach-O dependencies."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_native
from build_support import apple_architecture
from target_catalog import current_host


@unittest.skipUnless(sys.platform == "darwin", "macOS loader and signing tools")
class DarwinPackagingTests(unittest.TestCase):
    def test_package_universal_dependency_for_host(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        root = work / "install root"
        (root / "bin").mkdir(parents=True)
        library = work / "libprobe.dylib"
        binary = work / "probe"
        arch = apple_architecture(current_host()["arch"])
        clang = ["xcrun", "clang", "-Wl,-headerpad_max_install_names"]
        source = work / "answer.c"
        source.write_text("int answer(void) { return 42; }\n")
        subprocess.run(
            [*clang, "-dynamiclib", "-arch", "x86_64", "-arch", "arm64", source, "-o", library],
            check=True,
        )
        main = work / "main.c"
        main.write_text("extern int answer(void); int main(void) { return answer() != 42; }\n")
        subprocess.run([*clang, "-arch", arch, main, library, "-o", binary], check=True)
        staged = root / "bin" / binary.name
        shutil.copy2(binary, staged)
        copied = package_native.darwin(root, root, [binary], work, architecture=arch)
        self.assertEqual(copied, [library])
        linked = subprocess.check_output(["otool", "-L", staged], text=True)
        self.assertIn("@rpath/libprobe.dylib", linked)
        subprocess.run([staged], check=True)
