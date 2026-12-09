"""Exercise the R2 publication sequence with real package archives and an in-memory S3 service."""

import hashlib
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import boto3
from moto import mock_aws
from publish import publish, read_object


class PublicationTest(unittest.TestCase):
    bucket = "scoop-registry-test"
    index = "packages/test/draw.json"
    targets = ("aarch64-apple-ios", "aarch64-apple-ios-sim")

    def setUp(self):
        self.enterContext(mock_aws())
        self.client = boto3.client("s3", region_name="us-east-1")
        self.client.create_bucket(Bucket=self.bucket)
        self.pm = os.environ.get("SCOOP_PM", "scoop-pm")
        self.work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.run_operation("init")

    def run_operation(self, operation, argument=None):
        with tempfile.TemporaryDirectory(dir=self.work) as scratch:
            publish(self.client, self.bucket, self.pm, Path(scratch), operation, argument)

    def package(self, version, native=True):
        project = self.work / version
        (project / "src").mkdir(parents=True)
        config = f'schema = 1\n[cone]\ngroup = "test"\nname = "draw"\nversion = "{version}"\nkind = "library"\n'
        if native:
            config += f"supported-targets = {json.dumps(self.targets)}\n"
            config += (
                '[[native.libraries]]\nname = "draw"\nkind = "static"\n[native.libraries.files]\n'
            )
            for target in self.targets:
                file = Path(target) / "libdraw.a"
                config += f'"{target}" = "{file.as_posix()}"\n'
                (project / file.parent).mkdir()
                (project / file).write_bytes(b"!<arch>\n")
        (project / "Cone.toml").write_text(config)
        (project / "src/lib.scoop").write_text("package test.draw\npublic fun value(): Int = 42\n")
        output = self.work / "dist"
        subprocess.run(
            [self.pm, "package", project, "--target-dir", output], check=True, capture_output=True
        )
        return output / "package" / "test" / "draw" / f"{version}.tar.zst"

    def versions(self):
        data, _ = read_object(self.client, self.bucket, self.index)
        return json.loads(data)["versions"]

    def test_lifecycle(self):
        self.run_operation("init")
        self.run_operation("add", self.package("1.0.0", native=False))
        writes = []
        self.client.meta.events.register(
            "before-parameter-build.s3.PutObject",
            lambda params, **kwargs: writes.append(params["Key"]),
        )
        self.run_operation("add", self.package("1.1.0"))
        pure, native = self.versions()
        self.assertFalse(pure.get("native-archives"))
        self.assertEqual(set(native["native-archives"]), set(self.targets))
        archives = [native, *native["native-archives"].values()]
        self.assertEqual(writes[-1], self.index)
        self.assertCountEqual(writes[:-1], [rec["archive"] for rec in archives])
        for record in archives:
            data, _ = read_object(self.client, self.bucket, record["archive"])
            self.assertEqual(hashlib.sha256(data).hexdigest(), record["sha256"])

        writes.clear()
        self.run_operation("yank", "test:draw:1.1.0")
        self.assertEqual(self.versions()[1], {**native, "yanked": True})
        self.run_operation("yank", "test:draw:1.1.0")
        self.run_operation("site")
        page, _ = read_object(self.client, self.bucket, "index.html")
        self.assertIn("已撤回", page.decode())
        self.assertIn(self.targets[1], page.decode())
        self.run_operation("unyank", "test:draw:1.1.0")
        self.assertEqual(self.versions(), [pure, native])
        self.assertEqual(writes, [self.index, "index.html", self.index])

    def test_partial_release_can_resume_without_replacing_an_archive(self):
        self.run_operation("add", self.package("1.0.0", native=False))
        previous = self.versions()
        source = self.package("1.1.0")
        put = self.client.put_object

        def fail_native(**request):
            if request["Key"].endswith("/aarch64-apple-ios.tar.zst"):
                raise OSError("connection closed")
            return put(**request)

        with (
            patch.object(self.client, "put_object", side_effect=fail_native),
            self.assertRaisesRegex(OSError, "connection closed"),
        ):
            self.run_operation("add", source)
        self.assertEqual(self.versions(), previous)
        shared = "archives/test/draw/1.1.0.tar.zst"
        stored, etag = read_object(self.client, self.bucket, shared)
        self.assertEqual(stored, source.read_bytes())
        self.run_operation("add", source)
        self.assertEqual(read_object(self.client, self.bucket, shared)[1], etag)
        self.assertEqual(len(self.versions()), 2)

    def test_conflicting_archive_leaves_package_unpublished(self):
        source = self.package("1.0.0")
        key = "archives/test/draw/1.0.0.tar.zst"
        self.client.put_object(Bucket=self.bucket, Key=key, Body=b"other release")
        with self.assertRaisesRegex(ValueError, "different archive"):
            self.run_operation("add", source)
        self.assertEqual(read_object(self.client, self.bucket, key)[0], b"other release")
        self.assertIsNone(read_object(self.client, self.bucket, self.index)[0])

    def test_concurrent_yank_survives_add_retry(self):
        self.run_operation("add", self.package("1.0.0", native=False))
        source = self.package("1.1.0")
        put = self.client.put_object
        pending = True

        def interleave(**request):
            nonlocal pending
            if pending and request["Key"] == self.index:
                pending = False
                self.run_operation("yank", "test:draw:1.0.0")
            return put(**request)

        with (
            patch.object(self.client, "put_object", side_effect=interleave),
            self.assertRaisesRegex(ValueError, "changed during publication"),
        ):
            self.run_operation("add", source)
        self.assertEqual([(v["version"], v["yanked"]) for v in self.versions()], [("1.0.0", True)])
        self.run_operation("add", source)
        self.assertEqual(
            [(v["version"], v["yanked"]) for v in self.versions()],
            [("1.0.0", True), ("1.1.0", False)],
        )


if __name__ == "__main__":
    unittest.main()
