"""Offline Bunny Storage tests. Every HTTP connection and credential is a fixture."""
from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import io
import tempfile
import threading
import unittest
from http.client import BadStatusLine
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("runfob_upload", Path(__file__).with_name("upload.py"))
upload = importlib.util.module_from_spec(spec)
spec.loader.exec_module(upload)

KEY = "offline-placeholder"
PREFIX = "/runfob-sandwichfarm/"


class Response(io.BytesIO):
    def __init__(self, status, data=b""):
        super().__init__(data)
        self.status = status


class Storage:
    """A new single-request connection for every operation, with shared stored bytes."""

    def __init__(self):
        self.lock = threading.Lock()
        self.requests = []
        self.files = {}
        self.overrides = {}
        self.closed = 0

    def connection(self, host, timeout):
        if host != "storage.bunnycdn.com" or not 0 < timeout <= 30:
            raise AssertionError("Unexpected storage host or timeout")
        storage = self

        class Connection:
            def request(self, method, path, body, headers):
                with storage.lock:
                    storage.requests.append((method, path, body, headers))
                    events = storage.overrides.get((method, path), [])
                    if events:
                        event = events.pop(0)
                        if isinstance(event, Exception):
                            raise event
                        self.reply = event
                    elif method == "PUT":
                        storage.files[path] = body
                        self.reply = Response(201)
                    else:
                        self.reply = Response(200, storage.files[path])

            def getresponse(self):
                return self.reply

            def close(self):
                with storage.lock:
                    storage.closed += 1

        return Connection()


class UploadTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "site"
        self.root.mkdir()
        self.storage = Storage()
        self.env = {"BUNNY_STORAGE_PASSWORD": KEY}
        for target, name, value in [
            (upload, "HTTPSConnection", self.storage.connection),
            (upload.os, "environ", self.env),
        ]:
            replacement = patch.object(target, name, value)
            replacement.start()
            self.addCleanup(replacement.stop)
        delay = patch.object(upload.time, "sleep")
        self.sleep = delay.start()
        self.addCleanup(delay.stop)
        self.write("index.html", b"<h1>runfob</h1>")
        self.write("docs/index.html", b"<h1>Quick start</h1>")
        self.write("get", b"#!/bin/sh\nexit 1\n")
        self.write("ps", b"& {\n  exit 1\n}\n\n")
        self.write("index.md", b"# runfob\n")

    def write(self, name, contents):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents)

    def invoke(self, *args):
        messages = io.StringIO()
        with contextlib.redirect_stderr(messages), contextlib.redirect_stdout(messages):
            code = upload.main(list(args))
        self.assertNotIn(KEY, messages.getvalue())
        self.assertEqual(self.storage.closed, len(self.storage.requests))
        return code, messages.getvalue()

    def test_exact_host_zone_encoded_paths_types_body_and_uppercase_checksums(self):
        files = {
            "docs/assets/chunks/café #1+%.js": "text/javascript; charset=utf-8",
            "docs/assets/text.woff2": "font/woff2",
            "docs/assets/text.woff": "font/woff",
            "docs/hashmap.json": "application/json",
            ".well-known/ai-catalog.json": "application/ai-catalog+json",
            ".well-known/agent-skills/index.json": "application/json",
            ".well-known/agent-skills/runfob-plan/SKILL.md": "text/markdown; charset=utf-8",
            ".well-known/api-catalog": 'application/linkset+json; profile="https://www.rfc-editor.org/info/rfc9727"',
            "api/openapi.json": "application/vnd.oai.openapi+json",
            "api/v1/plans.json": "application/json",
            "_astro/drive.webp": "image/webp",
            "_astro/site.css": "text/css; charset=utf-8",
            "social.png": "image/png",
            "brand/runfob.svg": "image/svg+xml",
            "sitemap.xml": "application/xml; charset=utf-8",
            "llms-full.txt": "text/plain; charset=utf-8",
            "docs/credentials.md": "text/markdown; charset=utf-8",
            "docs/assets/credentials.md.example-hash.js": "text/javascript; charset=utf-8",
            "docs/assets/credentials.md.example-hash.lean.js": "text/javascript; charset=utf-8",
        }
        for name in files:
            self.write(name, b"\x00fixture\n\xff")
        files.update({
            "index.md": "text/markdown; charset=utf-8",
            "index.html": "text/html; charset=utf-8",
            "docs/index.html": "text/html; charset=utf-8",
            "get": "text/plain; charset=utf-8",
            "ps": "text/plain; charset=utf-8",
        })
        self.assertEqual(self.invoke(self.root)[0], 0)
        expected = {}
        for name, kind in files.items():
            remote = name.replace("café #1+%", "caf%C3%A9%20%231%2B%25")
            expected[PREFIX + remote] = (kind, (self.root / name).read_bytes())
        self.assertEqual(self.storage.files, {path: data for path, (_, data) in expected.items()})
        order = []
        verified = set()
        for method, path, body, headers in self.storage.requests:
            kind, data = expected[path]
            self.assertEqual(headers["AccessKey"], KEY)
            self.assertEqual(headers["Accept-Encoding"], "identity")
            order.append(2 if path in {PREFIX + "get", PREFIX + "ps"} else int(path.endswith(".html")))
            if method == "PUT":
                self.assertEqual(body, data)
                self.assertEqual(headers["Content-Type"], kind)
                self.assertEqual(headers["Checksum"], hashlib.sha256(data).hexdigest().upper())
            else:
                self.assertEqual(method, "GET")
                self.assertIsNone(body)
                self.assertNotIn("Checksum", headers)
                verified.add(path)
        self.assertEqual(verified, set(expected))
        self.assertEqual(len(order), 2 * len(files))
        self.assertEqual(order, sorted(order))

    def test_transient_failures_retry_only_the_failed_request(self):
        path = PREFIX + "index.md"
        self.storage.overrides[("PUT", path)] = [TimeoutError(KEY), Response(429)]
        self.storage.overrides[("GET", path)] = [Response(404), Response(503)]
        self.assertEqual(self.invoke(self.root)[0], 0)
        self.assertEqual([method for method, key, *_ in self.storage.requests if key == path],
                         ["PUT", "PUT", "PUT", "GET", "GET", "GET"])
        self.assertEqual([call.args for call in self.sleep.call_args_list], [(1,), (2,), (1,), (2,)])

    def test_redirects_auth_errors_and_wrong_success_codes_never_follow_or_retry(self):
        for method, status in [("PUT", 200), ("PUT", 307), ("GET", 301), ("GET", 201),
                               ("GET", 403), ("PUT", 401), ("PUT", 400)]:
            with self.subTest(method=method, status=status):
                self.storage.requests.clear()
                self.storage.closed = 0
                self.storage.overrides[(method, PREFIX + "index.md")] = [Response(status, KEY.encode())]
                code, message = self.invoke(self.root)
                self.assertEqual(code, 1)
                self.assertIn(f"HTTP {status}", message)
                self.assertEqual(len(self.storage.requests), 1 if method == "PUT" else 2)
                self.assertFalse(any(path.endswith(".html") for _, path, *_ in self.storage.requests))
        self.sleep.assert_not_called()

    def test_incomplete_oversized_and_malformed_responses_stop_at_the_retry_limit(self):
        self.storage.overrides[("GET", PREFIX + "index.md")] = [
            Response(200, b""), Response(200, b"# runfob\nextra"), BadStatusLine(KEY)]
        code, message = self.invoke(self.root)
        self.assertEqual(code, 1)
        self.assertIn("BadStatusLine", message)
        self.assertEqual(len(self.storage.requests), 4)
        self.assertEqual(self.sleep.call_count, 2)

    def test_transport_failure_before_request_is_bounded_and_sanitized(self):
        with patch.object(upload, "HTTPSConnection", side_effect=OSError(KEY)) as factory:
            code, message = self.invoke(self.root)
        self.assertEqual(code, 1)
        self.assertIn("OSError", message)
        self.assertEqual(factory.call_count, 3)
        self.assertEqual(self.storage.requests, [])

    def test_unverified_html_blocks_both_installers(self):
        self.storage.overrides[("GET", PREFIX + "docs/index.html")] = [Response(200, b"other") for _ in range(3)]
        code, message = self.invoke(self.root)
        self.assertEqual(code, 1)
        self.assertIn("downloaded bytes differ", message)
        self.assertNotIn(PREFIX + "get", self.storage.files)
        self.assertNotIn(PREFIX + "ps", self.storage.files)

    def test_power_shell_readback_requires_even_the_final_blank_line(self):
        truncated = (self.root / "ps").read_bytes()[:-1]
        self.storage.overrides[("GET", PREFIX + "ps")] = [Response(200, truncated) for _ in range(3)]
        code, message = self.invoke(self.root)
        self.assertEqual(code, 1)
        self.assertIn("GET ps", message)
        self.assertIn("downloaded bytes differ", message)

    def test_missing_credentials_malformed_headers_and_usage_fail_offline(self):
        self.assertEqual(self.invoke()[0], 2)
        self.assertEqual(self.invoke(self.root, "extra")[0], 2)
        self.env.clear()
        self.assertEqual(self.invoke(self.root)[0], 2)
        for password in ["", " ", "trailing ", "header\r\nvalue", "café"]:
            self.env["BUNNY_STORAGE_PASSWORD"] = password
            self.assertEqual(self.invoke(self.root)[0], 2)
        self.assertEqual(self.storage.requests, [])

    def test_rejects_hidden_files_secrets_and_incomplete_sites_before_any_request(self):
        for path in [".env", ".git/config", "docs/.private", "credentials.json", "docs/assets/secret.js",
                     ".well-known/unknown.json", ".well-known/.env", ".well-known/agent-skills/other/SKILL.md",
                     "api/v1/profile.json", "api/openapi.yaml",
                     "docs/assets/token.css", "_astro/backup.pem", "release.img", "unlisted.txt"]:
            with self.subTest(path=path):
                self.write(path, b"hidden")
                self.assertEqual(self.invoke(self.root)[0], 1)
                (self.root / path).unlink()
                if path == ".git/config":
                    (self.root / ".git").rmdir()
        for contents in [b" ", b"@@VERSION@@"]:
            self.write("get", contents)
            self.assertEqual(self.invoke(self.root)[0], 1)
        (self.root / "get").unlink()
        self.assertEqual(self.invoke(self.root)[0], 1)
        self.assertEqual(self.storage.requests, [])

    def test_rejects_links_to_files_directories_and_the_site_root(self):
        link = self.root.parent / "linked"
        link.symlink_to(self.root, target_is_directory=True)
        self.assertEqual(self.invoke(link)[0], 1)
        (self.root / "assets").symlink_to(self.root / "docs", target_is_directory=True)
        self.assertEqual(self.invoke(self.root)[0], 1)
        (self.root / "assets").unlink()
        (self.root / "robots.txt").symlink_to(self.root / "index.md")
        self.assertEqual(self.invoke(self.root)[0], 1)
        self.assertEqual(self.storage.requests, [])


if __name__ == "__main__":
    unittest.main()
