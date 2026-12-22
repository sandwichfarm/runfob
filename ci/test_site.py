"""Exercise CDN response checks without contacting a live site."""
import importlib.util
import unittest
from email.message import Message
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("check_site", Path(__file__).with_name("check_site.py"))
site = importlib.util.module_from_spec(spec)
spec.loader.exec_module(site)


def headers(mime="text/html", *, vary=True, cors=True, nosniff=True):
    result = Message()
    result["Content-Type"] = mime
    result["Vary"] = "Accept-Encoding"
    if vary:
        result["Vary"] = "Accept, Accept-Encoding"
    if cors:
        result["Access-Control-Allow-Origin"] = "*"
    if nosniff:
        result["X-Content-Type-Options"] = "nosniff"
    return result


class PublicSite(unittest.TestCase):
    def test_exact_bytes_types_and_headers(self):
        for key in ["index.md", "get", "ps", "api/openapi.json", ".well-known/api-catalog", "docs/boot.html"]:
            mime = site.TYPES.get(key) or site.TYPES[Path(key).suffix]
            site.validate(key, b"example", 200, headers(mime), b"example")
            for code, fields, body in [(200, headers(mime), b"example\n"), (302, headers(mime), b"example"),
                                       (200, headers("application/x-wrong"), b"example"),
                                       (200, headers(mime, nosniff=False), b"example")]:
                with self.assertRaises(ValueError):
                    site.validate(key, b"example", code, fields, body)
        for key, fields in [("index.md", headers("text/markdown", vary=False)),
                            ("api/v1/plans.json", headers("application/json", cors=False)),
                            ("_astro/example.js", headers("text/plain"))]:
            with self.assertRaises(ValueError):
                site.validate(key, b"data", 200, fields, b"data")

    def test_alternate_requires_exact_local_redirect_and_cache_key(self):
        good = site.ORIGIN + "/docs/boot.md"
        for code, url, vary in [(302, good, False), (301, good, True), (302, good + "?other", True),
                                (302, "https://example.org/docs/boot.md", True)]:
            fields = headers(vary=vary)
            fields["Location"] = url
            with self.assertRaises(ValueError):
                site.validate("docs/boot.html", b"", code, fields, b"", alternate=True)
        fields = headers()
        fields["Location"] = good
        site.validate("docs/boot.html", b"", 302, fields, b"", alternate=True)

    def test_soft_404_or_wrong_error_body_fails(self):
        site.validate("docs/404.html", b"page", 404, headers(), b"page\n", missing=True)
        for code, body in [(200, b"page"), (404, b"wrong")]:
            with self.assertRaises(ValueError):
                site.validate("docs/404.html", b"page", code, headers(), body, missing=True)

    def test_every_route_and_variant_retries_only_transient_misses(self):
        files = {path: path.encode() for path in site.REQUIRED}
        files["docs/boot.html"] = b"html"
        files["docs/boot.md"] = b"markdown"
        calls = []

        def reply(route, accept, limit):
            self.assertGreater(limit, 32)
            calls.append((route, accept))
            key = route[1:] + ("index.html" if route.endswith("/") else "")
            if accept == "text/markdown":
                fields = headers()
                fields["Location"] = site.ORIGIN + "/" + key.removesuffix(".html") + ".md"
                return 302, fields, b""
            if route == "/docs/no-such-runfob-guide":
                return 404, headers(), files["docs/404.html"]
            if route == "/get" and calls.count((route, accept)) == 1:
                raise TimeoutError
            mime = site.TYPES.get(key) or site.TYPES.get(Path(key).suffix, "application/octet-stream")
            return 200, headers(mime), files[key]

        with patch.object(site, "fetch", reply), patch.object(site.time, "sleep") as pause:
            count = site.verify(files)
            self.assertEqual(count, len(files) + 2 + 5 + 1)
            self.assertEqual(len(calls), count + 1)
            self.assertIn(("/", "text/markdown"), calls)
            self.assertIn(("/docs/boot.html", "text/markdown"), calls)
            pause.assert_called_once_with(1)
            with self.assertRaises(ValueError):
                site.verify({})

        with patch.object(site, "fetch", side_effect=TimeoutError), patch.object(site.time, "sleep"):
            with self.assertRaises(RuntimeError):
                site.verify(files)

    def test_transport_limits_reads_and_closes_without_following_redirects(self):
        with patch.object(site, "HTTPSConnection") as factory:
            connection = factory.return_value
            response = connection.getresponse.return_value
            response.status = 302
            response.headers = headers()
            response.read.return_value = b"body"
            self.assertEqual(site.fetch("/docs/test page", "*/*", 42)[0], 302)
            factory.assert_called_once_with(site.HOST, timeout=15)
            connection.request.assert_called_once_with("GET", "/docs/test%20page",
                                                       headers={"Accept": "*/*", "Accept-Encoding": "identity"})
            response.read.assert_called_once_with(42)
            connection.close.assert_called_once()
