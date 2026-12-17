"""Exercise real downloads, concurrent reuse and interrupted publication."""

import hashlib
import http.server
import io
import os
import sys
import tarfile
import tempfile
import threading
import tomllib
import unittest
import zipfile
from argparse import Namespace
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import download_support
import package_inputs
import prepare_support


class DownloadTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="downloads with spaces-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.requests = []
        self.body = b"fixed upstream input"
        self.interrupted = False
        self.responses = {}
        owner = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                owner.requests.append(self.path)
                body = owner.responses.get(self.path, owner.body)
                self.send_response(200)
                self.send_header(
                    "Content-Length", str(len(body) + (10 if owner.interrupted else 0))
                )
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.url = f"http://127.0.0.1:{server.server_port}/input"

    def obtain(self, version="1", **kwargs):
        return download_support.obtain(
            self.root / "downloads" / f"sample-{version}-input", self.url, **kwargs
        )

    def test_concurrent_download_and_later_hit_do_not_request_or_hash_again(self):
        with ThreadPoolExecutor(max_workers=4) as pool:
            paths = list(
                pool.map(
                    lambda _: self.obtain(sha256=hashlib.sha256(self.body).hexdigest()), range(4)
                )
            )
        self.assertEqual(len(set(paths)), 1)
        self.assertEqual(paths[0].read_bytes(), self.body)
        with patch.object(
            download_support.hashlib, "sha256", side_effect=AssertionError("cache was hashed")
        ):
            self.assertEqual(self.obtain(sha256="unused on hit"), paths[0])
        self.assertEqual(len(self.requests), 1)
        self.obtain("2")
        self.assertEqual(len(self.requests), 2)
        self.assertTrue(paths[0].is_file())

    def test_interrupted_and_wrong_digest_downloads_do_not_publish(self):
        self.interrupted = True
        with self.assertRaises((ValueError, http.client.IncompleteRead)):
            self.obtain()
        final = self.root / "downloads/sample-1-input"
        self.assertFalse(final.exists())
        self.assertFalse(final.with_name("sample-1-input.part").exists())
        self.interrupted = False
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            self.obtain(sha256="0" * 64)
        self.assertFalse(final.exists())
        self.assertEqual(self.obtain().read_bytes(), self.body)

    def test_directory_precedence_and_local_fallback(self):
        with patch.dict(os.environ, {"SCOOP_DOWNLOAD_DIR": str(self.root / "environment")}):
            self.assertEqual(download_support.download_directory(), self.root / "environment")
            self.assertEqual(
                download_support.download_directory(self.root / "explicit"), self.root / "explicit"
            )
        local = self.root / "vendor-input"
        local.write_bytes(self.body)
        self.assertEqual(self.obtain(local=local), local)
        self.assertEqual(self.requests, [])
        cached = self.obtain()
        self.assertEqual(self.obtain(local=local), cached)
        self.assertTrue(local.is_file())

    def test_support_download_checks_sha256_once_and_reuses_the_versioned_archive(self):
        target = "aarch64-apple-darwin"
        args = Namespace(
            support_dir=None,
            host=target,
            work_dir=self.root / "work",
            download_dir=self.root / "downloads",
        )
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w:xz") as package:
            for name in ("profile/profile.a", "profile/LICENSE.TXT"):
                entry = tarfile.TarInfo(name)
                entry.size = len(self.body)
                package.addfile(entry, io.BytesIO(self.body))
        filename = f"target-{target}.tar.xz"
        archive = args.download_dir / "scoop-support" / prepare_support.TAG / filename
        digest = hashlib.sha256(buffer.getvalue()).hexdigest()
        self.responses["/input/SHA256SUMS"] = f"{digest}  {filename}\n".encode()
        with patch.object(prepare_support, "RELEASE_URL", self.url):
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                prepare_support.prepare(args, "target", target)
            self.assertFalse(archive.exists())
            self.responses["/input/" + filename] = buffer.getvalue()
            prefix = prepare_support.prepare(args, "target", target)
            self.assertEqual((prefix / "profile/profile.a").read_bytes(), self.body)
            with patch.object(tarfile, "open", side_effect=AssertionError("archive reopened")):
                self.assertEqual(prepare_support.prepare(args, "target", target), prefix)
            args.work_dir = self.root / "other"
            self.assertNotEqual(prepare_support.prepare(args, "target", target), prefix)
        self.assertEqual(
            self.requests, ["/input/SHA256SUMS", "/input/" + filename, "/input/" + filename]
        )
        self.assertTrue(archive.is_file())

    def test_mingw_work_directories_reuse_the_download_and_completed_extraction(self):
        version = tomllib.loads(package_inputs.RELEASE_CONFIG.read_text())["llvm_mingw"]
        name = f"llvm-mingw-{version}-ucrt-x86_64"
        data = io.BytesIO()
        with zipfile.ZipFile(data, "w") as archive:
            archive.writestr(f"{name}/bin/clang.exe", b"compiler input")
        self.body = data.getvalue()

        def from_server(destination, url):
            return download_support.obtain(destination, self.url)

        with patch.object(package_inputs, "obtain", side_effect=from_server):
            first = package_inputs.prepare_mingw(self.root / "downloads", self.root / "one", "ucrt")
            second = package_inputs.prepare_mingw(
                self.root / "downloads", self.root / "two", "ucrt"
            )
            with patch.object(zipfile, "ZipFile", side_effect=AssertionError("archive reopened")):
                again = package_inputs.prepare_mingw(
                    self.root / "downloads", self.root / "one", "ucrt"
                )
        self.assertEqual(first, again)
        self.assertNotEqual(first, second)
        self.assertEqual((first / "bin/clang.exe").read_bytes(), b"compiler input")
        self.assertEqual((second / "bin/clang.exe").read_bytes(), b"compiler input")
        self.assertEqual(len(self.requests), 1)
        self.assertTrue((self.root / "downloads" / (name + ".zip")).is_file())


if __name__ == "__main__":
    unittest.main()
