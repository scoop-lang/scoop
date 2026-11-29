"""Exercise release selection and merging independently produced host fragments."""

import hashlib
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_manifest
from build_support import RELEASE_CONFIG
from target_catalog import (
    HMOS_PRODUCER,
    HMOS_TARGET,
    HOSTS,
    TARGETS,
    host_definition,
    produced_targets,
)


class ManifestTests(unittest.TestCase):
    def produce(self, root, host):
        root.mkdir()
        targets = produced_targets(host)
        components = ["sources", "vendor", "bin-" + host]
        if any(TARGETS[target]["os"] == "ios" for target in targets):
            components.append("ios")
        for target in targets:
            if TARGETS[target]["os"] == "ios":
                continue
            components.append("lib-base-" + target)
            if "musl" not in target and target != HMOS_TARGET:
                components.append("lib-gui-" + target)
            if "llvm-mingw" in target or target == HMOS_TARGET:
                components.append("native-" + target)
        names = []
        for component in components:
            name = f"scoop-1.2.3-{component}.tar.xz"
            (root / name).write_bytes(component.encode())
            names.append(name)
        (root / "scoop-1.2.3-llvm-sources.tar.xz").write_bytes(b"retired archive")
        return package_manifest.produce(
            root,
            "1.2.3",
            "revision",
            host,
            targets,
            names,
            tomllib.loads(RELEASE_CONFIG.read_text()),
        )

    def test_release_hosts_share_one_source_selection_and_keep_target_dependencies(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            hosts = (
                "aarch64-apple-darwin",
                "x86_64-unknown-linux-gnu",
                "aarch64-unknown-linux-gnu",
                "x86_64-pc-windows-gnullvm",
            )
            fragments = []
            for host in hosts:
                directory = root / host
                self.produce(directory, host)
                fragments.append(directory / f"manifest-{host}.toml")
                self.assertNotIn("sources", tomllib.loads(fragments[-1].read_text())["archives"])
            fragments.append(root / hosts[0] / "manifest-shared.toml")
            merged = package_manifest.merge(fragments)
            package_manifest.write(root / "manifest.toml", merged)
            actual = tomllib.loads((root / "manifest.toml").read_text())
            self.assertEqual(set(actual["hosts"]), set(hosts))
            distributed = {
                target for host in hosts for target in host_definition(host)["distribution_targets"]
            }
            self.assertEqual(set(actual["targets"]), distributed)
            self.assertEqual(actual["hosts"]["aarch64-apple-darwin"]["ios"], "ios")
            self.assertEqual(
                [h for h, info in actual["hosts"].items() if "ios" in info],
                ["aarch64-apple-darwin"],
            )
            for target in ("aarch64-apple-ios", "aarch64-apple-ios-sim"):
                self.assertIn(target, actual["hosts"]["aarch64-apple-darwin"]["targets"])
                self.assertEqual(actual["targets"][target]["base"], "ios")
                self.assertNotIn(f"lib-base-{target}", actual["archives"])
                self.assertNotIn("gui", actual["targets"][target])
                self.assertNotIn("system_cones", actual["targets"][target]["requirements"])
            for arch in ("x86_64", "aarch64"):
                gnu = f"{arch}-unknown-linux-gnu"
                musl = f"{arch}-unknown-linux-musl"
                self.assertEqual(actual["hosts"][gnu]["targets"], [gnu, musl, HMOS_TARGET])
                self.assertEqual(actual["targets"][gnu]["gui"], f"lib-gui-{gnu}")
                self.assertEqual(actual["targets"][musl]["base"], f"lib-base-{musl}")
                self.assertNotIn("gui", actual["targets"][musl])
            for crt in ("ucrt", "msvcrt"):
                target = f"x86_64-w64-windows-llvm-mingw-{crt}"
                self.assertEqual(actual["targets"][target]["native"], "native-" + target)
            self.assertNotIn("llvm-sources", actual["archives"])
            self.assertEqual(actual["targets"][HMOS_TARGET]["native"], "native-" + HMOS_TARGET)
            self.assertNotIn("gui", actual["targets"][HMOS_TARGET])
            for host in hosts:
                self.assertIn(HMOS_TARGET, actual["hosts"][host]["targets"])
            self.assertEqual(actual["archives"]["sources"]["size"], len(b"sources"))
            self.assertEqual(
                actual["archives"]["sources"]["sha256"], hashlib.sha256(b"sources").hexdigest()
            )

    def test_missing_component_and_conflicting_release_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            host = "aarch64-apple-darwin"
            manifest = self.produce(root / "host", host)
            del manifest["archives"]["lib-base-aarch64-apple-darwin"]
            with self.assertRaisesRegex(ValueError, "Missing component"):
                package_manifest.validate(manifest)
            shared = root / "host/manifest-shared.toml"
            content = tomllib.loads(shared.read_text())
            content["revision"] = "another revision"
            package_manifest.write(shared, content)
            with self.assertRaisesRegex(ValueError, "Release identity differs"):
                package_manifest.merge([root / "host" / f"manifest-{host}.toml", shared])

    def test_shared_hmos_components_are_produced_once_for_all_registered_hosts(self):
        producers = [
            host["rust_target"]
            for host in HOSTS
            if HMOS_TARGET in produced_targets(host["rust_target"])
        ]
        self.assertEqual(producers, [HMOS_PRODUCER])
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            fragments = []
            for host in HOSTS:
                name = host["rust_target"]
                self.produce(root / name, name)
                fragments.append(root / name / f"manifest-{name}.toml")
            shared = root / HMOS_PRODUCER / "manifest-shared.toml"
            merged = package_manifest.merge([*fragments, shared])
            for host in HOSTS:
                self.assertIn(HMOS_TARGET, merged["hosts"][host["rust_target"]]["targets"])
            without_producer = [path for path in fragments if path.parent.name != HMOS_PRODUCER]
            with self.assertRaisesRegex(ValueError, "Missing shared target"):
                package_manifest.merge([*without_producer, shared])


if __name__ == "__main__":
    unittest.main()
