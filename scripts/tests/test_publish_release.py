"""Verify R2 object paths and publication order without contacting the release bucket."""

import hashlib
import io
import subprocess
import sys
import tempfile
import tomllib
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch
from urllib.parse import urljoin

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import package_manifest
import publish_release
from target_catalog import host_definition, release_plan

HOST_PLATFORMS = {
    "aarch64-apple-darwin": "macos",
    "x86_64-unknown-linux-gnu": "linux",
    "aarch64-unknown-linux-gnu": "linux",
    "x86_64-pc-windows-gnullvm": "windows",
}


class PublishReleaseTests(unittest.TestCase):
    def setUp(self):
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory())) / "release packages"
        self.work.mkdir()
        self.manifest_path = self.work / "manifest.toml"
        self.manifest = {
            "schema": 3,
            "version": "1.2.3",
            "release": "1.2.3",
            "revision": "revision",
            "tooling": "tooling",
            "hosts": {},
            "targets": {},
            "archives": {},
        }
        self.platforms = {"tooling": "shared"}
        targets = list(release_plan(HOST_PLATFORMS))
        for host, platform in HOST_PLATFORMS.items():
            component = "toolchain-" + host
            self.manifest["hosts"][host] = {
                "toolchain": component,
                "default-target": host_definition(host)["default_target"],
                "targets": targets,
            }
            self.platforms[component] = platform
        for target in targets:
            component = "target-" + target
            self.manifest["targets"][target] = {"target": component}
            self.platforms[component] = "targets"
        for component in self.platforms:
            filename = f"scoop-1.2.3-{component}.tar.xz"
            contents = component.encode()
            (self.work / filename).write_bytes(contents)
            self.manifest["archives"][component] = {
                "path": filename,
                "size": len(contents),
                "sha256": hashlib.sha256(contents).hexdigest(),
            }
        self.remote = {"latest.toml": b"previous release"}
        self.commands = []
        self.failed_key = None
        self.enterContext(patch.object(publish_release.subprocess, "run", side_effect=self.upload))
        self.enterContext(redirect_stdout(io.StringIO()))

    def upload(self, command, *, check):
        self.assertTrue(check)
        self.assertEqual(command[:3], ["aws", "s3", "cp"])
        self.assertEqual(command[command.index("--endpoint-url") + 1], "https://r2.example.test")
        key = command[4].removeprefix("s3://scoop-releases/")
        self.commands.append(command)
        if key == self.failed_key:
            raise subprocess.CalledProcessError(1, command)
        self.remote[key] = Path(command[3]).read_bytes()
        return subprocess.CompletedProcess(command, 0)

    def publish(self, *, latest=True):
        package_manifest.write(self.manifest_path, self.manifest)
        publish_release.publish(
            self.manifest_path, "scoop-releases", "https://r2.example.test", latest=latest
        )

    def test_stable_release_paths_preserve_packages_and_publish_indexes_last(self):
        self.publish()
        version = self.manifest["version"]
        index_key = f"versions/{version}.toml"
        index = tomllib.loads(self.remote[index_key].decode())
        self.assertEqual(index.keys(), self.manifest.keys())
        for section in ("schema", "version", "release", "revision", "hosts", "targets", "tooling"):
            self.assertEqual(index[section], self.manifest[section])
        for component, archive in self.manifest["archives"].items():
            key = f"{version}/{self.platforms[component]}/{archive['path']}"
            rewritten = index["archives"][component]
            self.assertEqual(rewritten, {**archive, "path": "../" + key})
            self.assertEqual(
                urljoin("https://release.scoop-lang.org/" + index_key, rewritten["path"]),
                "https://release.scoop-lang.org/" + key,
            )
            self.assertEqual(self.remote[key], (self.work / archive["path"]).read_bytes())
        self.assertEqual(
            tomllib.loads(self.remote["latest.toml"].decode()),
            {"schema": 1, "release": self.manifest["release"], "manifest": index_key},
        )
        destinations = [command[4] for command in self.commands]
        self.assertEqual(
            destinations[-2:],
            [f"s3://scoop-releases/{index_key}", "s3://scoop-releases/latest.toml"],
        )
        self.assertEqual(len(self.commands), len(self.platforms) + 2)
        for command in self.commands[:-1]:
            self.assertEqual(
                command[command.index("--cache-control") + 1],
                "public, max-age=31536000, immutable",
            )
        self.assertEqual(self.commands[-1][-1], "no-cache")
        self.assertEqual(tomllib.loads(self.manifest_path.read_text()), self.manifest)

    def test_prerelease_updates_latest_after_publishing_the_version_index(self):
        version = "1.2.3-alpha.1"
        self.manifest["version"] = self.manifest["release"] = version
        self.publish()
        key = f"versions/{version}.toml"
        self.assertEqual(tomllib.loads(self.remote[key].decode())["version"], version)
        self.assertEqual(
            tomllib.loads(self.remote["latest.toml"].decode()),
            {"schema": 1, "release": version, "manifest": key},
        )
        self.assertEqual(
            [command[4] for command in self.commands[-2:]],
            [f"s3://scoop-releases/{key}", "s3://scoop-releases/latest.toml"],
        )
        self.assertEqual(self.commands[-1][-1], "no-cache")

    def test_explicit_version_only_upload_preserves_latest(self):
        self.manifest["version"] = self.manifest["release"] = "1.2.3-alpha.1"
        self.publish(latest=False)
        self.assertIn("versions/1.2.3-alpha.1.toml", self.remote)
        self.assertEqual(self.remote["latest.toml"], b"previous release")
        self.assertEqual(len(self.commands), len(self.platforms) + 1)

    def test_archive_upload_failure_does_not_publish_indexes(self):
        component = "target-aarch64-unknown-linux-ohos"
        filename = self.manifest["archives"][component]["path"]
        self.failed_key = "1.2.3/targets/" + filename
        with self.assertRaises(subprocess.CalledProcessError):
            self.publish()
        self.assertNotIn("versions/1.2.3.toml", self.remote)
        self.assertEqual(self.remote["latest.toml"], b"previous release")

    def test_fixed_index_upload_failure_preserves_latest(self):
        self.failed_key = "versions/1.2.3.toml"
        with self.assertRaises(subprocess.CalledProcessError):
            self.publish()
        self.assertEqual(self.remote["latest.toml"], b"previous release")
        self.assertEqual(len(self.commands), len(self.platforms) + 1)


if __name__ == "__main__":
    unittest.main()
