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
from registry_catalog import CATALOG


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

    def package(self, version, native=True, name="draw", description=None):
        project = self.work / name / version
        (project / "src").mkdir(parents=True)
        config = f'schema = 1\n[cone]\ngroup = "test"\nname = "{name}"\nversion = "{version}"\nkind = "library"\n'
        if description is not None:
            config += f'description = "{description}"\nkeywords = ["绘图", "Vector"]\n'
            (project / "README.md").write_text("# Drawing with Scoop")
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
        return output / "package" / "test" / name / f"{version}.tar.zst"

    def entries(self):
        document = json.loads(read_object(self.client, self.bucket, CATALOG)[0])
        self.assertEqual((document["schema"], document["search"]), (1, 1))
        return document["packages"]

    def versions(self):
        data, _ = read_object(self.client, self.bucket, self.index)
        return json.loads(data)["versions"]

    def test_marked_page_creates_catalog_once(self):
        page = b'<!doctype html><meta name="scoop-registry-catalog" content="packages.json">'
        self.client.put_object(Bucket=self.bucket, Key="index.html", Body=page)
        self.run_operation("add", self.package("1.0.0", native=False))
        self.run_operation("site")
        body, _ = read_object(self.client, self.bucket, CATALOG)
        self.assertEqual(json.loads(body)["packages"][0]["path"], self.index)
        self.assertEqual(self.entries()[0]["versions"][0]["version"], "1.0.0")
        self.assertEqual(read_object(self.client, self.bucket, "index.html")[0], page)
        self.run_operation("add", self.package("1.1.0", native=False))
        with patch.object(self.client, "put_object") as writes:
            self.run_operation("site")
            writes.assert_not_called()

    def test_runtime_catalog(self):
        page = b"<!doctype html><title>Custom registry</title>"
        put = self.client.put_object
        put(Bucket=self.bucket, Key="index.html", Body=page)
        initial = {
            "schema": 1,
            "packages": [
                {
                    "path": self.index,
                    "description": "Drawing",
                    "category": "graphics",
                    "icon": "brush",
                    "color": "cyan",
                    "versions": ["obsolete"],
                },
                {"path": "packages/test/deleted.json"},
            ],
        }
        put(Bucket=self.bucket, Key=CATALOG, Body=json.dumps(initial).encode())
        self.run_operation("add", self.package("1.2.0", native=False))
        self.run_operation("site")
        [entry] = self.entries()
        self.assertEqual(entry["description"], "Drawing")
        self.assertEqual(entry["categories"], ["graphics"])
        self.assertEqual(entry["versions"][0]["version"], "1.2.0")
        self.run_operation("add", self.package("1.3.0", description="New description"))
        self.assertEqual(self.entries()[0]["description"], "New description")
        self.run_operation("yank", "test:draw:1.3.0")
        [entry] = self.entries()
        self.assertEqual(entry["description"], "Drawing")
        self.assertEqual((entry["icon"], entry["color"]), ("brush", "cyan"))
        self.run_operation("add", self.package("1.0.0", name="another"))
        put(Bucket=self.bucket, Key="packages/ignored/extra/file.json", Body=b"{}")
        self.run_operation("site")
        self.assertEqual([e["name"] for e in self.entries()], ["another", "draw"])
        self.assertEqual(read_object(self.client, self.bucket, "index.html")[0], page)

    def test_metadata_rebuild_and_cache_headers(self):
        self.run_operation("add", self.package("1.0.0", description="绘图工具"))
        detail = "metadata/test/draw/1.0.0.json"
        original = self.entries()
        self.assertEqual(original[0]["keywords"], ["绘图", "Vector"])
        self.assertNotIn("Drawing with Scoop", str(original))
        # Seed an earlier registry in a second bucket with only its published inputs.
        old = "scoop-legacy-registry"
        self.client.create_bucket(Bucket=old)
        for key in ["config.json", self.index, "archives/test/draw/1.0.0.tar.zst"]:
            data, _ = read_object(self.client, self.bucket, key)
            self.client.put_object(Bucket=old, Key=key, Body=data)
        self.bucket = old
        self.run_operation("reindex")
        self.assertEqual(self.entries(), original)
        self.assertEqual(
            json.loads(read_object(self.client, old, detail)[0])["metadata"]["long-description"],
            "# Drawing with Scoop",
        )
        self.assertEqual(
            self.client.head_object(Bucket=old, Key=CATALOG)["CacheControl"],
            "public, max-age=3600, stale-if-error=86400",
        )
        self.assertIn("immutable", self.client.head_object(Bucket=old, Key=detail)["CacheControl"])
        reads = []
        self.client.meta.events.register(
            "before-parameter-build.s3.GetObject",
            lambda params, **kwargs: reads.append(params["Key"]),
        )
        self.run_operation("add", self.package("1.1.0", native=False))
        self.run_operation("yank", "test:draw:1.1.0")
        self.assertFalse(any(k.startswith("metadata/") for k in reads), reads)
        self.run_operation("reindex")
        self.assertIn(detail, reads)
        self.assertFalse(any(k.startswith("archives/") for k in reads), reads)

    def test_catalog_conflicts_and_same_package_yank(self):
        other = self.package("1.0.0", name="other")
        put = self.client.put_object
        pending = [
            lambda: self.run_operation("add", other),
            lambda: self.run_operation("yank", "test:draw:1.0.0"),
        ]

        def interleave(**request):
            if request["Key"] == CATALOG and pending:
                pending.pop(0)()
            return put(**request)

        with patch.object(self.client, "put_object", side_effect=interleave):
            self.run_operation("add", self.package("1.0.0"))
        self.assertFalse(pending)
        self.assertEqual([e["name"] for e in self.entries()], ["draw", "other"])
        self.assertTrue(self.entries()[0]["versions"][0]["yanked"])

    def test_retry_after_sparse_commit_repairs_catalog(self):
        archive = self.package("1.2.0")
        put = self.client.put_object

        def interrupt(**request):
            if request["Key"] == CATALOG:
                raise OSError("interrupted catalog write")
            return put(**request)

        with (
            patch.object(self.client, "put_object", side_effect=interrupt),
            self.assertRaises(OSError),
        ):
            self.run_operation("add", archive)
        self.assertEqual(self.entries(), [])
        self.assertEqual(self.versions()[0]["version"], "1.2.0")
        self.run_operation("add", archive)
        self.assertEqual(self.entries()[0]["versions"][0]["version"], "1.2.0")

    def test_unknown_catalog_is_not_overwritten(self):
        original = b'{"schema": 2, "packages": []}'
        self.client.put_object(Bucket=self.bucket, Key=CATALOG, Body=original)
        with self.assertRaisesRegex(ValueError, "packages.json"):
            self.run_operation("site")
        self.assertEqual(read_object(self.client, self.bucket, CATALOG)[0], original)
        self.assertIsNone(read_object(self.client, self.bucket, "index.html")[0])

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
        self.assertEqual(writes[-3:], ["metadata/test/draw/1.1.0.json", self.index, CATALOG])
        self.assertEqual(self.entries()[0]["versions"][0]["supported-targets"], list(self.targets))
        self.assertCountEqual(writes[:-3], [rec["archive"] for rec in archives])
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
        self.assertEqual(writes, [self.index, CATALOG, "index.html", self.index, CATALOG])
        self.assertFalse(self.entries()[0]["versions"][0]["yanked"])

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
