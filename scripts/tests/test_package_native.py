"""Exercise host packaging of shared libraries."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_native
from build_support import apple_architecture
from target_catalog import current_host


class WindowsPackagingTests(unittest.TestCase):
    def setUp(self):
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.root = self.work / "package"
        (self.root / "bin").mkdir(parents=True)
        self.system = self.work / "Windows/System32"
        self.system.mkdir(parents=True)
        self.enterContext(patch.dict(os.environ, SYSTEMROOT=str(self.system.parent), PATH=""))

    def package(self, imports):
        def readobj(tool, option, source):
            return "\n".join(f"  Name: {name}" for name in imports[Path(source).name])

        with patch.object(package_native, "output", readobj):
            return package_native.windows(self.root, self.root, [self.work / "tool.exe"], self.work)

    def test_system_imports_stop_at_the_loader_boundary(self):
        (self.system / "comdlg32.dll").touch()
        (self.system / "vcruntime140.dll").write_bytes(b"system copy")
        private = self.work / "vcruntime140.dll"
        private.write_bytes(b"python copy")
        copied = self.package(
            {
                "tool.exe": [
                    "comdlg32.dll",
                    "vcruntime140.dll",
                    "ext-ms-win32-subsystem-query-l1-1-0.dll",
                ],
                private.name: ["API-MS-Win-Core-Synch-L1-2-0.dll"],
            }
        )
        self.assertEqual(copied, [private])
        self.assertEqual((self.root / "bin" / private.name).read_bytes(), b"python copy")
        self.assertFalse((self.root / "bin/comdlg32.dll").exists())

    def test_missing_private_dependency_is_an_error(self):
        with self.assertRaisesRegex(
            ValueError, r"cannot locate dependency missing.dll of .*tool.exe"
        ):
            self.package({"tool.exe": ["missing.dll"]})


@unittest.skipUnless(sys.platform == "darwin", "macOS loader and signing tools")
class DarwinPackagingTests(unittest.TestCase):
    def test_relocate_debugger_from_a_framework_to_a_python_dylib(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        root = work / "install root"
        (root / "bin").mkdir(parents=True)
        library = work / "libpython3.13.dylib"
        debugger = work / "debugger"
        arch = apple_architecture(current_host()["arch"])
        clang = ["xcrun", "clang", "-arch", arch, "-Wl,-headerpad_max_install_names"]
        source = work / "probe.c"
        source.write_text("int answer(void) { return 42; }\n")
        producer = "/builder/Python.framework/Versions/3.13/Python"
        subprocess.run(
            [*clang, "-dynamiclib", "-install_name", producer, source, "-o", library], check=True
        )
        main = work / "main.c"
        main.write_text("extern int answer(void); int main(void) { return answer() != 42; }\n")
        subprocess.run([*clang, main, library, "-o", debugger], check=True)
        staged = root / "bin" / debugger.name
        shutil.copy2(debugger, staged)
        copied = package_native.darwin(
            root, root, [debugger], work, architecture=arch, python_library=library
        )
        self.assertEqual(copied, [library])
        linked = subprocess.check_output(["otool", "-L", staged], text=True)
        self.assertIn("@rpath/libpython3.13.dylib", linked)
        self.assertNotIn(producer, linked)
        subprocess.run([staged], check=True)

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
