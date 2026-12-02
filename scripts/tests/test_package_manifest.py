"""Validate component relationships for all release producers and local subsets."""

import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_manifest
from build_support import RELEASE_CONFIG
from package_component import target_entry
from package_sources import GROUPS
from target_catalog import HMOS_TARGET, IOS_TARGETS, produced_targets


class ManifestTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.release = tomllib.loads(RELEASE_CONFIG.read_text())
        self.paths = {}
        for component in ("tools", "sources", *GROUPS):
            self.fragment(component)
        self.hosts = [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "x86_64-pc-windows-gnullvm",
        ]
        for name in self.hosts:
            self.fragment(
                "bin-" + name, hosts={name: package_manifest.host_entry(name, self.release)}
            )
            for target in produced_targets(name):
                row = target_entry(target, "musl" not in target, self.release)
                self.fragment(row["base"], targets={target: row})
                for key in ("gui", "native"):
                    if key in row:
                        self.fragment(row[key])

    def fragment(self, name, **tables):
        self.assertNotIn(name, self.paths)
        path = self.root / ("manifest-" + name + ".toml")
        self.paths[name] = path
        package_manifest.write(
            path,
            dict(
                schema=2,
                release="v1",
                version="1",
                revision="abc",
                archives={name: {"path": name + ".tar.xz", "size": 1, "sha256": "a" * 64}},
                **tables,
            ),
        )

    def test_release_references_shared_tools_vendor_and_one_producer_per_target(self):
        manifest = package_manifest.merge(self.paths.values())
        self.assertEqual(set(manifest["hosts"]), set(self.hosts))
        for host in manifest["hosts"].values():
            self.assertIn(HMOS_TARGET, host["targets"])
        self.assertEqual(set(manifest["hosts"]["aarch64-apple-darwin"]["ios"]), set(IOS_TARGETS))
        for name in IOS_TARGETS:
            self.assertEqual(manifest["targets"][name]["gui"], "lib-gui-" + name)
            self.assertEqual(manifest["targets"][name]["base"], "lib-base-" + name)
        self.assertEqual(manifest["targets"][HMOS_TARGET]["native"], "native-" + HMOS_TARGET)
        for target, row in manifest["targets"].items():
            self.assertEqual("gui" in row, "musl" not in target)
            self.assertEqual("vendor-gui" in row, "gui" in row)
            self.assertIn("vendor-base-common", row["vendor-base"])
        self.assertEqual(manifest["tools"], "tools")

    def test_complete_and_local_merges_detect_missing_planned_artifacts(self):
        missing = "lib-base-" + HMOS_TARGET
        with self.assertRaisesRegex(ValueError, "Missing target"):
            package_manifest.merge([v for k, v in self.paths.items() if k != missing])
        with self.assertRaisesRegex(ValueError, "Missing component archives"):
            package_manifest.merge([v for k, v in self.paths.items() if k != "vendor-gui-common"])
        selected = {k: v for k, v in self.paths.items() if k != "lib-base-" + IOS_TARGETS[1]}
        local = package_manifest.merge(selected.values(), local=True)
        self.assertNotIn("ios", local["hosts"]["aarch64-apple-darwin"])
        path = self.paths["tools"]
        data = tomllib.loads(path.read_text())
        data["revision"] = "another-revision"
        package_manifest.write(path, data)
        with self.assertRaisesRegex(ValueError, "Release identity differs"):
            package_manifest.merge(self.paths.values())
