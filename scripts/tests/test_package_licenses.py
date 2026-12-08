"""Cover licenses for each component package and shared Cargo dependencies."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_licenses
from package_sources import BASE_GROUPS, base_vendor


class ComponentLicenseTests(unittest.TestCase):
    def stage_markdown_licenses(self, sysroot):
        for cone in ("scoop.markdown", "scoop.ui.markdown"):
            directory = sysroot / "src" / cone
            directory.mkdir(parents=True, exist_ok=True)
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                (directory / name).write_text(cone + " " + name)
            (directory / "licenses").mkdir(exist_ok=True)
        for name in ("commonmark-js.txt", "whatwg-html.txt", "turndown.txt"):
            (sysroot / "src/scoop.markdown/licenses" / name).write_text(name + " notice")
        (sysroot / "src/scoop.ui.markdown/licenses/prism.txt").write_text("Prism MIT notice")

    def stage_text_licenses(self, sysroot):
        self.stage_markdown_licenses(sysroot)
        text = sysroot / "vendor/text_backend"
        for directory in (
            "unicode",
            "encoding",
            "punycode",
            "segmenter",
            "segmenter/data",
            "segmenter/collections",
            "segmenter/zerotrie",
            "width",
            "idna",
        ):
            source = text / directory
            source.mkdir(parents=True, exist_ok=True)
            (source / "LICENSE").write_text(f"{directory} license")
        (text / "punycode/LICENSE-MIT").write_text("Punycode MIT license")
        (text / "width/COPYRIGHT").write_text("Unicode width notice")

    def test_bin_licenses_keep_shared_feature_dependencies_without_dev_crates(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            repository = root / "repository"
            repository.mkdir()

            def package(name, external=True):
                directory = root / "crates" / name
                directory.mkdir(parents=True, exist_ok=True)
                (directory / "LICENSE").write_text(f"{name} license")
                return {
                    "id": name,
                    "name": name,
                    "version": "1.0.0",
                    "source": "registry" if external else None,
                    "manifest_path": str(directory / "Cargo.toml"),
                    "license": "MPL-2.0" if name == "pubgrub" else "MIT",
                    "license_file": None,
                }

            def node(name, normal=(), dev=()):
                return {
                    "id": name,
                    "deps": [
                        {"pkg": target, "dep_kinds": [{"kind": kind}]}
                        for targets, kind in ((normal, None), (dev, "dev"))
                        for target in targets
                    ],
                }

            main = {
                "packages": [
                    package("scoop", False),
                    package("scoop-pm", False),
                    package("shared"),
                    package("main-only"),
                    package("pubgrub"),
                ],
                "resolve": {
                    "nodes": [
                        node("scoop", ["shared"]),
                        node("scoop-pm", ["pubgrub"]),
                        node("pubgrub"),
                        node("shared", ["main-only"]),
                        node("main-only"),
                    ]
                },
            }
            example = {
                "packages": [
                    package("scoop-example", False),
                    package("shared"),
                    package("example-only"),
                    package("test-only"),
                ],
                "resolve": {
                    "nodes": [
                        node("scoop-example", ["shared"], ["test-only"]),
                        node("shared", ["example-only"]),
                        node("example-only"),
                        node("test-only"),
                    ]
                },
            }
            bundle = {
                "packages": [package("scoop-bundle", False), package("bundle-only")],
                "resolve": {"nodes": [node("scoop-bundle", ["bundle-only"]), node("bundle-only")]},
            }
            ios = {
                "packages": [package("scoop-ios", False), package("ios-only")],
                "resolve": {"nodes": [node("scoop-ios", ["ios-only"]), node("ios-only")]},
            }
            hmos = {
                "packages": [package("scoop-hmos", False), package("hmos-only")],
                "resolve": {"nodes": [node("scoop-hmos", ["hmos-only"]), node("hmos-only")]},
            }
            installation = root / "installation"
            with patch.object(
                package_licenses.subprocess,
                "check_output",
                side_effect=[json.dumps(data) for data in (main, example, bundle, hmos, ios)],
            ) as metadata:
                package_licenses.collect_bin(installation, repository, "aarch64-apple-darwin")
                self.assertEqual(
                    [call.kwargs["cwd"] for call in metadata.call_args_list],
                    [
                        repository,
                        repository / "tooling/scoop-example",
                        repository / "tooling/scoop-bundle",
                        repository / "tooling/scoop-hmos",
                        repository / "tooling/scoop-ios",
                    ],
                )
            licenses = installation / "share/licenses"
            for name in (
                "shared",
                "main-only",
                "example-only",
                "bundle-only",
                "ios-only",
                "hmos-only",
                "pubgrub",
            ):
                self.assertEqual(
                    (licenses / f"{name}-1.0.0/LICENSE").read_text(), f"{name} license"
                )
            self.assertIn("| pubgrub-1.0.0 | MPL-2.0 |", (licenses / "README.md").read_text())
            self.assertFalse((licenses / "test-only-1.0.0").exists())
            self.assertEqual((licenses / "README.md").read_text().count("| shared-1.0.0 |"), 1)

    def test_vendor_and_base_licenses_cover_upstream_inputs(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            sysroot = root / "sysroot"
            uring = sysroot / "vendor/liburing/2.15"
            uring.mkdir(parents=True)
            (uring / "COPYING").write_text("liburing license")
            self.stage_text_licenses(sysroot)
            installation = root / "installation"
            target = "x86_64-unknown-linux-gnu"
            for group in base_vendor(target):
                for name in BASE_GROUPS.get(group, ()):
                    (sysroot / "vendor" / name).mkdir(exist_ok=True)
            unwind = sysroot / "lib" / target / "unwind/share/libunwind/LICENSE.TXT"
            unwind.parent.mkdir(parents=True)
            unwind.touch()
            package_licenses.collect_base_libraries(installation, sysroot, target)
            base = installation / f"share/licenses/lib-base-{target}"
            self.assertEqual((base / "liburing/COPYING").read_text(), "liburing license")
            self.assertEqual((base / "WHATWG-Encoding/LICENSE").read_text(), "encoding license")
            self.assertEqual((base / "Unicode-18.0.0/LICENSE").read_text(), "unicode license")
            self.assertEqual(
                (base / "CommonMark-JS/commonmark-js.txt").read_text(), "commonmark-js.txt notice"
            )
            self.assertEqual(
                (base / "WHATWG-HTML/whatwg-html.txt").read_text(), "whatwg-html.txt notice"
            )
            self.assertFalse((base / "Prism").exists())
            self.assertEqual(
                (base / "ICU4X-Segmenter-Data-2.4.0/LICENSE").read_text(),
                "segmenter/data license",
            )

    def test_llvm_licenses_include_python_and_collected_gcc_runtime(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "llvm-source"
            (source / "llvm").mkdir(parents=True)
            (source / "llvm/LICENSE.TXT").write_text("LLVM license")
            python = root / "python-LICENSE.txt"
            python.write_text("PSF license")
            installation = root / "installation"
            package_licenses.collect_llvm(
                installation,
                source,
                "x86_64-unknown-linux-gnu",
                [root / "libstdc++.so.6"],
                python,
            )
            licenses = installation / "share/licenses/llvm"
            self.assertEqual((licenses / "LLVM/LICENSE.TXT").read_text(), "LLVM license")
            self.assertEqual((licenses / "Python/python-LICENSE.txt").read_text(), "PSF license")
            table = (licenses / "README.md").read_text()
            self.assertIn("| LLVM | Apache-2.0 WITH LLVM-exception |", table)
            self.assertIn("| GCC-runtime | GPL with GCC Runtime Library Exception |", table)

    def test_text_licenses_cover_adopted_sources_without_target_rust_standard_library(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            target = "aarch64-apple-darwin"
            notices = root / "sysroot/lib" / target / "rust-std"
            notices.mkdir(parents=True)
            (notices / "COPYRIGHT-library.txt").write_text("Rust license")
            for group in base_vendor(target):
                for name in BASE_GROUPS.get(group, ()):
                    (root / "sysroot/vendor" / name).mkdir(parents=True)
            self.stage_text_licenses(root / "sysroot")
            installation = root / "installation"
            package_licenses.collect_base_libraries(installation, root / "sysroot", target)
            licenses = installation / f"share/licenses/lib-base-{target}"
            self.assertEqual(
                (licenses / "Punycode-idna-1.1.0/LICENSE-MIT").read_text(),
                "Punycode MIT license",
            )
            self.assertEqual(
                (licenses / "unicode-width-0.2.3/COPYRIGHT").read_text(),
                "Unicode width notice",
            )
            self.assertFalse((licenses / f"Rust-std-{target}").exists())
            self.assertNotIn("Rust-std", (licenses / "README.md").read_text())

    def test_linux_gui_licenses_follow_the_gui_package(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            target = "x86_64-unknown-linux-gnu"
            vendor = root / "sysroot/vendor/skia"
            vendor.mkdir(parents=True)
            (vendor / "LICENSE-skia").write_text("Skia license")
            (vendor / "LICENSE-expat").write_text("Expat license")
            icons = root / "sysroot/src/scoop.icons.lucide"
            icons.mkdir(parents=True)
            (icons / "LICENSE").write_text("Lucide ISC and MIT license")
            library = root / "sysroot/lib" / target
            for relative, content in (
                ("unwind/share/libunwind/LICENSE.TXT", "LLVM license"),
                ("gtk-licenses/gtk4/COPYING", "GTK license"),
                ("tray-licenses/libdbusmenu/COPYING", "dbusmenu license"),
            ):
                (library / relative).parent.mkdir(parents=True)
                (library / relative).write_text(content)
            for group in base_vendor(target):
                for name in BASE_GROUPS.get(group, ()):
                    directory = root / "sysroot/vendor" / name
                    if name == "liburing":
                        directory /= "2.15"
                    directory.mkdir(parents=True)
            self.stage_text_licenses(root / "sysroot")
            installation = root / "installation"
            package_licenses.collect_base_libraries(installation, root / "sysroot", target)
            package_licenses.collect_gui_libraries(installation, root / "sysroot", target)
            base = installation / f"share/licenses/lib-base-{target}"
            gui = installation / f"share/licenses/lib-gui-{target}"
            self.assertTrue((base / "libunwind/LICENSE.TXT").is_file())
            self.assertFalse((base / "GTK-gtk4").exists())
            self.assertFalse((base / "Skia").exists())
            self.assertEqual(
                (gui / "GTK-gtk4/COPYING").read_text(),
                "GTK license",
            )
            self.assertEqual(
                (gui / "Tray-libdbusmenu/COPYING").read_text(),
                "dbusmenu license",
            )
            self.assertNotIn("Rust-std", (gui / "README.md").read_text())
            self.assertEqual((gui / "Skia/LICENSE-expat").read_text(), "Expat license")
            self.assertEqual((gui / "Lucide/LICENSE").read_text(), "Lucide ISC and MIT license")
            self.assertEqual((gui / "Prism/prism.txt").read_text(), "Prism MIT notice")
            self.assertFalse((gui / "CommonMark-JS").exists())

    def test_svg_dependencies_ship_licenses_in_darwin_and_windows_gui_packages(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            self.stage_markdown_licenses(root / "sysroot")
            vendor = root / "sysroot/vendor/skia"
            vendor.mkdir(parents=True)
            (vendor / "LICENSE-skia").write_text("Skia license")
            (vendor / "LICENSE-expat").write_text("Expat license")
            icons = root / "sysroot/src/scoop.icons.lucide"
            icons.mkdir(parents=True)
            (icons / "LICENSE").write_text("Lucide ISC and MIT license")
            for target in ("aarch64-apple-darwin", "x86_64-pc-windows-msvc-ucrt"):
                installation = root / target
                package_licenses.collect_gui_libraries(installation, root / "sysroot", target)
                licenses = installation / f"share/licenses/lib-gui-{target}"
                self.assertEqual((licenses / "Skia/LICENSE-expat").read_text(), "Expat license")
                self.assertEqual((licenses / "Skia/LICENSE-skia").read_text(), "Skia license")
                self.assertEqual(
                    (licenses / "Lucide/LICENSE").read_text(), "Lucide ISC and MIT license"
                )


if __name__ == "__main__":
    unittest.main()
