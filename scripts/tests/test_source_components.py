"""Keep Scoop navigation sources separate from upstream build inputs."""

import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_component
import package_libraries
import package_sources
from build_llvm import VERSION


class SourceComponentTests(unittest.TestCase):
    def test_packaged_readme_relocates_repository_tooling_links(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            readme = root / "src/scoop.os.ios/README.md"
            readme.parent.mkdir(parents=True)
            guide = "tooling/scoop-ios/README.md"
            readme.write_text(f"[iOS guide](../../../{guide})\n[App source](src/app.scoop)\n")

            package_sources.relocate_markdown_links(root, "abc123+modified")

            self.assertEqual(
                readme.read_text(),
                f"[iOS guide](https://github.com/scoop-lang/scoop/blob/abc123/{guide})\n"
                "[App source](src/app.scoop)\n",
            )

    def test_scoop_backends_replace_native_archives_in_base_resources(self):
        for target in ("aarch64-apple-darwin", "aarch64-unknown-linux-ohos"):
            files = package_libraries.library_files(
                Path("sysroot"),
                target,
                "lib-base",
                ["scoop.text.backend", "scoop.idna", "scoop.http", "scoop.url"],
            )
            names = {str(relative) for _, relative in files}
            self.assertIn(f"lib/{target}/scoop.text.backend.slib", names)
            self.assertIn(f"lib/{target}/scoop.idna.slib", names)
            self.assertIn(f"lib/{target}/scoop.http.slib", names)
            self.assertIn(f"lib/{target}/scoop.url.slib", names)
            self.assertFalse(any("uriparser" in name for name in names))
            self.assertFalse(any("scoop_text_backend" in name for name in names))
            self.assertFalse(any("nghttp2" in name or "llhttp" in name for name in names))

    def test_glue_and_headers_remain_with_cones_and_patches_follow_upstream(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            repository = root / "repository"
            sysroot = repository / "sysroot"
            own = (
                "src/scoop.demo/Cone.toml",
                "src/scoop.demo/src/demo.scoop",
                "src/scoop.demo/native/glue.c",
                "src/scoop.demo/ios/App.xcconfig",
                "src/scoop.demo/ios/App.xcodeproj/project.pbxproj",
                "src/scoop.demo/ios/App.xcodeproj/xcshareddata/xcschemes/App.xcscheme",
                "src/scoop.text.backend/src/unicode/normalize.scoop",
                "src/scoop.text.backend/src/data/properties.bin",
                "src/scoop.http/src/backend/hpack/huffman_dfa.bin",
                "include/scoop_app.h",
                "include/scoop_rt.h",
                "include/scoop_runtime_metadata_v1.h",
                "share/scoop/examples/catalog.toml",
            )
            llvm = f"vendor/llvm-project/{VERSION}"
            upstream = (
                "vendor/ryu/source.tar.xz",
                "vendor/ryu/LICENSE",
                f"{llvm}/README.md",
                f"{llvm}/patches/backend.patch",
            )
            local = (
                "src/scoop.demo/ios/Local.xcconfig",
                "src/scoop.demo/ios/App.xcodeproj/project.xcworkspace/contents.xcworkspacedata",
                "src/scoop.demo/ios/App.xcodeproj/xcuserdata/dev.xcuserdatad/UserInterfaceState",
            )
            for name in (*own, *upstream, *local):
                path = (repository / "runtime" if name.startswith("include/") else sysroot) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(name)
            patch_file = repository / "scripts/patches/lldb-scoop-source-names.patch"
            patch_file.parent.mkdir(parents=True)
            patch_file.write_text("LLDB patch")
            llvm_source = root / "llvm-source"
            (llvm_source / "llvm").mkdir(parents=True)
            (llvm_source / "llvm/LICENSE.TXT").write_text("LLVM license")
            downloads = root / "downloads"
            downloads.mkdir()
            archive = downloads / "selected.tar.xz"
            archive.write_bytes(b"selected original archive")
            (downloads / "older-version.tar.xz").write_bytes(b"unselected")
            args = SimpleNamespace(
                prepared_sysroot=sysroot,
                revision="abc",
                llvm_source=llvm_source,
                llvm_archive=archive,
            )
            sources = root / "sources"
            vendor = root / "vendor"
            with patch.object(package_sources, "ROOT", repository):
                package_component.copy_files(
                    package_sources.source_files(), sources, package_sources.source_ignores
                )
                selected = package_sources.vendor_files("vendor-llvm", args)
                selected.append((sysroot / "vendor/ryu", Path("vendor/ryu")))
                package_component.copy_files(selected, vendor)
            for name in own:
                self.assertEqual((sources / name).read_text(), name)
            for name in local:
                self.assertFalse((sources / name).exists())
            self.assertFalse((sources / "vendor").exists())
            self.assertFalse((vendor / "src").exists())
            for name in upstream:
                self.assertEqual((vendor / name).read_text(), name)
            self.assertEqual(
                (vendor / llvm / "patches/lldb-scoop-source-names.patch").read_text(), "LLDB patch"
            )
            self.assertEqual(
                (vendor / llvm / f"llvm-project-{VERSION}.src.tar.xz").read_bytes(),
                archive.read_bytes(),
            )
            self.assertFalse(any(path.name == "older-version.tar.xz" for path in vendor.rglob("*")))


if __name__ == "__main__":
    unittest.main()
