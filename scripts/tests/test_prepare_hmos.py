"""Check HarmonyOS native SDK preparation."""

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import prepare_hmos


class HmosSdkTests(unittest.TestCase):
    def sdk(self, root):
        root.mkdir()
        (root / "oh-uni-package.json").write_text('{"name": "native"}\n')
        for name in [
            "NOTICE.txt",
            "llvm/NOTICE",
            "llvm/bin/clang",
            "build-tools/cmake/bin/cmake",
            "sysroot/usr/include/stdio.h",
            "sysroot/usr/include/aarch64-linux-ohos/bits/alltypes.h",
            "sysroot/usr/include/x86_64-linux-ohos/bits/alltypes.h",
            "sysroot/usr/lib/aarch64-linux-ohos/libc.so",
            "sysroot/usr/lib/aarch64-linux-ohos/Scrt1.o",
            "sysroot/usr/lib/x86_64-linux-ohos/libc.so",
            "llvm/include/libcxx-ohos/include/c++/v1/string",
            *(f"llvm/lib/aarch64-linux-ohos/{name}" for name in prepare_hmos.CXX_LIBRARIES),
            *(
                f"llvm/lib/clang/15.0.4/lib/aarch64-linux-ohos/{name}"
                for name in prepare_hmos.COMPILER_RT
            ),
        ]:
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(name)
        return root

    def test_stages_only_arm64_and_common_target_resources(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sdk = self.sdk(root / "SDK")
            sysroot = root / "scoop"
            destination = sysroot / "lib" / prepare_hmos.TARGET / "native"
            selected = prepare_hmos.stage_native_sdk(sdk, destination)
            self.assertEqual(selected, destination / "sysroot")
            self.assertTrue((selected / "usr/lib/aarch64-linux-ohos/libc.so").is_file())
            self.assertTrue((selected / "usr/include/aarch64-linux-ohos/bits/alltypes.h").is_file())
            self.assertFalse((selected / "usr/include/x86_64-linux-ohos").exists())
            self.assertFalse((selected / "usr/lib/x86_64-linux-ohos").exists())
            self.assertFalse((destination / "llvm/bin").exists())
            self.assertFalse((destination / "build-tools").exists())
            (sdk / "sysroot/usr/include/stdio.h").write_text("updated stdio")
            prepare_hmos.stage_native_sdk(sdk, destination)
            self.assertEqual((selected / "usr/include/stdio.h").read_text(), "updated stdio")


if __name__ == "__main__":
    unittest.main()
