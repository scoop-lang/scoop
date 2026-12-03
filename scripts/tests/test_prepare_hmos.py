"""Check the portable SDK resource selection and failed preparation publication."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_licenses
import prepare_hmos


class HmosSdkTests(unittest.TestCase):
    def sdk(self, root, version="26.0.1.121"):
        root.mkdir()
        (root / "oh-uni-package.json").write_text(json.dumps({"version": version}))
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

    def test_stages_only_arm64_and_common_target_resources_with_licenses(self):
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
            package = root / "package"
            package_licenses.collect_hmos_native(package, sysroot)
            self.assertTrue(
                (
                    package / "share/licenses" / ("native-" + prepare_hmos.TARGET) / "LLVM/NOTICE"
                ).is_file()
            )
            (sdk / "sysroot/usr/include/stdio.h").write_text("updated stdio")
            prepare_hmos.stage_native_sdk(sdk, destination)
            self.assertEqual((selected / "usr/include/stdio.h").read_text(), "updated stdio")

    def test_stages_the_selected_sdk_manifest_and_resources_together(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sdk = self.sdk(root / "SDK")
            destination = root / "installed"
            prepare_hmos.stage_native_sdk(sdk, destination)
            updated = self.sdk(root / "updated", "27.0.0.1")
            (updated / "NOTICE.txt").write_text("updated SDK notice")
            prepare_hmos.stage_native_sdk(updated, destination)
            manifest = Path("oh-uni-package.json")
            self.assertEqual(
                (destination / manifest).read_bytes(), (updated / manifest).read_bytes()
            )
            self.assertEqual((destination / "NOTICE.txt").read_text(), "updated SDK notice")

            incomplete = self.sdk(root / "incomplete")
            (incomplete / "llvm/lib/aarch64-linux-ohos/libunwind.a").unlink()
            with self.assertRaises(FileNotFoundError):
                prepare_hmos.stage_native_sdk(incomplete, destination)
            self.assertEqual((destination / "NOTICE.txt").read_text(), "updated SDK notice")

    def test_base_notices_include_runtime_and_prepared_dependency_upstreams(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in (
                "num-bigint",
                "ryu",
                "libbacktrace",
                "pcre2",
                "uriparser",
                "openssl",
                "text_backend",
                "nghttp2",
                "zstd",
                "zlib-ng",
                "brotli",
                "llhttp",
                "publicsuffix",
            ):
                source = root / "sysroot/vendor" / name
                source.mkdir(parents=True)
                (source / "LICENSE").write_text(name)
            text = root / "sysroot/vendor/text_backend"
            (text / "packages.json").write_text("[]")
            rust = root / "sysroot/lib" / prepare_hmos.TARGET / "rust-std"
            rust.mkdir(parents=True)
            (rust / "MIT.txt").write_text("Rust MIT notice")
            package_licenses.collect_base_libraries(
                root / "package", root / "sysroot", prepare_hmos.TARGET
            )
            notices = root / "package/share/licenses" / ("lib-base-" + prepare_hmos.TARGET)
            self.assertEqual((notices / "ryu/LICENSE").read_text(), "ryu")
            self.assertEqual((notices / "pcre2/LICENSE").read_text(), "pcre2")
            self.assertEqual((notices / "openssl/LICENSE").read_text(), "openssl")
            self.assertEqual(
                (notices / ("Rust-std-" + prepare_hmos.TARGET) / "MIT.txt").read_text(),
                "Rust MIT notice",
            )


if __name__ == "__main__":
    unittest.main()
