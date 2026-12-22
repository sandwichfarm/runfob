"""Offline tests for the release metadata and the two-pass publishing flow."""

import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

if __package__:
    from . import manifest
else:
    import manifest


IDS = ("efi", "host", "worker", "node", "python", "rust", "native")
VERSION = "0.1.0"


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="runfob release ")
        self.addCleanup(temp.cleanup)
        self.assets = Path(temp.name) / "assets"
        self.assets.mkdir()
        self.index = self.assets / "release.json"
        self.sums = self.assets / "SHA256SUMS"
        self.entries = []
        for name in IDS:
            filename = "efi.img" if name == "efi" else name + ".squashfs"
            body = name.encode() * (600_000 if name == "host" else 1)
            (self.assets / filename).write_bytes(body)
            entry = {
                "id": name, "filename": filename, "bytes": len(body),
                "sha256": hashlib.sha256(body).hexdigest(),
                "version": "6.12+deb13-amd64" if name in ("host", "efi") else "1.2.3",
                "label": "" if name in ("host", "efi") else name + "-1.0",
            }
            self.entries.append(entry)
            (self.assets / (name + ".json")).write_text(json.dumps(entry, indent=2))
        for name in ("host.SHA256SUMS", "rust.sbom.json", "native.licenses.tar.gz",
                     "host.sources.tsv", "worker.sources.json", "runfob-sources-1+deb13.tar",
                     "runfob-x86_64-pc-windows-msvc.exe"):
            (self.assets / name).write_bytes(b"auxiliary asset")

    def build(self, **kwargs):
        manifest.build(VERSION, self.assets, **kwargs)

    def expected_sums(self):
        files = sorted(self.assets.iterdir(), key=lambda path: path.name)
        return "".join(
            hashlib.sha256(path.read_bytes()).hexdigest() + "  " + path.name + "\n"
            for path in files if path != self.sums and not path.name.endswith(".sig")
        ).encode()

    def test_command_line_builds_deterministic_canonical_records(self):
        cmd = [sys.executable, manifest.__file__, "--version", VERSION, "--assets", str(self.assets)]
        subprocess.run(cmd, check=True)
        document = {"schema": 1, "version": VERSION, "components": self.entries}
        expected = json.dumps(document, sort_keys=True, separators=(",", ":")).encode() + b"\n"
        self.assertEqual(self.index.read_bytes(), expected)
        checksums = self.expected_sums()
        self.assertEqual(self.sums.read_bytes(), checksums)
        before = [manifest.identity(path.stat()) for path in (self.index, self.sums)]
        subprocess.run(cmd + ["--verify"], check=True)
        self.assertEqual([manifest.identity(path.stat()) for path in (self.index, self.sums)], before)
        self.build()
        self.assertEqual(self.index.read_bytes(), expected)
        self.assertEqual(self.sums.read_bytes(), checksums)

    def test_checksums_only_never_rewrites_the_signed_release(self):
        self.build()
        before = manifest.identity(self.index.stat())
        (self.assets / "get").write_bytes(b"bootstrap")
        (self.assets / "ps").write_bytes(b"bootstrap")
        (self.assets / "release.json.sig").write_bytes(b"opaque")
        (self.assets / "SHA256SUMS.sig").write_bytes(b"opaque")
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            self.build(verify=True)
        manifest.main(["--version", VERSION, "--assets", str(self.assets), "--checksums-only"])
        self.assertEqual(before, manifest.identity(self.index.stat()))
        self.assertEqual(self.sums.read_bytes(), self.expected_sums())
        (self.assets / "release.json.sig").write_bytes(b"changed externally")
        self.build(verify=True)

    def test_manifest_and_checksums_are_compared_byte_for_byte(self):
        self.build()
        for path in (self.index, self.sums):
            original = path.read_bytes()
            for bad in (original + b"\n", original[1:], b"!" + original[1:]):
                with self.subTest(path=path, size=len(bad)):
                    path.write_bytes(bad)
                    with self.assertRaisesRegex(ValueError, path.name):
                        self.build(verify=True)
                    self.assertEqual(path.read_bytes(), bad)
                    if path == self.index:
                        with self.assertRaisesRegex(ValueError, "release.json"):
                            self.build(checksums_only=True)
            path.unlink()
            with self.assertRaisesRegex(ValueError, "Missing"):
                self.build(verify=True)
            path.write_bytes(original)
        self.build(verify=True)

    def test_verification_detects_auxiliary_modification_deletion_and_addition(self):
        self.build()
        extra = self.assets / "host.sources.tsv"
        extra.write_bytes(b"changed content")
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            self.build(verify=True)
        extra.unlink()
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            self.build(verify=True)
        extra.write_bytes(b"auxiliary asset")
        (self.assets / "extra").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "SHA256SUMS"):
            self.build(verify=True)

    def test_rejects_replaced_missing_empty_and_oversized_images(self):
        self.build()
        old = (self.index.read_bytes(), self.sums.read_bytes())
        image = self.assets / "efi.img"
        for data in (b"EFI", b"efi trailing", b""):
            image.write_bytes(data)
            for mode in ({}, {"verify": True}, {"checksums_only": True}):
                with self.assertRaisesRegex(ValueError, "efi.img"):
                    self.build(**mode)
            self.assertEqual((self.index.read_bytes(), self.sums.read_bytes()), old)
        with image.open("wb") as stream:
            stream.truncate(2**31)
        with self.assertRaisesRegex(ValueError, "2 GiB"):
            self.build()
        image.unlink()
        with self.assertRaisesRegex(ValueError, "Missing efi.img"):
            self.build()

    def test_rejects_ambiguous_malformed_or_missing_sidecars(self):
        path = self.assets / "worker.json"
        valid = path.read_bytes()
        for bad in (b"[]", b"{}", b"\xff", b"not-json", b" " * 65537,
                    b'{"id":"worker",' + valid[1:], b"[" * 1500 + b"]" * 1500):
            path.write_bytes(bad)
            with self.assertRaisesRegex(ValueError, "worker.json"):
                self.build()
        path.unlink()
        with self.assertRaisesRegex(ValueError, "Missing component"):
            self.build()
        self.assertFalse(self.index.exists())
        self.assertFalse(self.sums.exists())

    def test_requires_exact_typed_fields_that_match_the_payload(self):
        item = self.entries[0]
        for key, value in (
            ("id", "host"), ("filename", "../efi.img"), ("extra", True),
            ("version", 1), ("version", ""), ("version", "v\n2"), ("version", "x" * 129),
            ("label", None), ("label", "x,y"), ("label", "x" * 101),
            ("bytes", True), ("bytes", 3.0), ("bytes", -1), ("bytes", "3"),
            ("sha256", item["sha256"].upper()), ("sha256", None),
        ):
            with self.subTest(key=key, value=value):
                (self.assets / "efi.json").write_text(json.dumps({**item, key: value}))
                with self.assertRaises(ValueError):
                    self.build()

    def test_release_version_and_command_errors(self):
        manifest.build("0.1.0-rc.3", self.assets)
        with self.assertRaisesRegex(ValueError, "release.json"):
            self.build(verify=True)
        for version in ("v0.1.0", "00.1.0", "x", "0.1.0\n", "0.1.0-" + "x" * 128):
            with self.assertRaises(ValueError):
                manifest.build(version, self.assets)
        stderr = io.StringIO()
        argv = [manifest.__file__, "--version", VERSION, "--assets", str(self.assets), "--verify"]
        with contextlib.redirect_stderr(stderr), self.assertRaises(SystemExit) as result:
            with mock.patch.object(sys, "argv", argv):
                runpy.run_path(manifest.__file__, run_name="__main__")
        self.assertEqual(result.exception.code, 2)
        self.assertIn("release.json", stderr.getvalue())

    def test_rejects_unsafe_names_links_pipes_and_subdirectories(self):
        for name in ("-bad", "bad\nname", "a\\b", "sha256sums", ".hidden"):
            extra = self.assets / name
            extra.touch()
            with self.assertRaisesRegex(ValueError, "filename"):
                self.build()
            extra.unlink()
        nested = self.assets / "folder"
        nested.mkdir()
        with self.assertRaisesRegex(ValueError, "regular release file"):
            self.build()
        nested.rmdir()
        fifo = self.assets / "pipe"
        os.mkfifo(fifo)
        with self.assertRaisesRegex(ValueError, "regular release file"):
            self.build()
        fifo.unlink()
        link = self.assets.parent / "link"
        link.symlink_to(self.assets, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "directory"):
            manifest.build(VERSION, link)
        for name in ("extra.sig", "release.json", "SHA256SUMS"):
            entry = self.assets / name
            entry.symlink_to(self.assets / "efi.img")
            with self.assertRaisesRegex(ValueError, "regular release file"):
                self.build()
            entry.unlink()
        self.assertEqual((self.assets / "efi.img").read_bytes(), b"efi")

    def test_rejects_replacements_between_inventory_and_hashing(self):
        path = self.assets / "efi.img"
        original = manifest.identity(path.stat())
        path.rename(self.assets / "original")
        path.write_bytes(b"efi")
        with self.assertRaisesRegex(ValueError, "changed before hashing"):
            manifest.read_asset(path, original)
        snapshot = manifest.inventory(self.assets)
        with mock.patch.object(manifest, "inventory", side_effect=[snapshot, {}]):
            with self.assertRaisesRegex(ValueError, "directory changed"):
                self.build()
        self.assertFalse(self.index.exists())
        self.assertFalse(self.sums.exists())

    def test_rejects_writes_during_a_streaming_read(self):
        path = self.assets / "host.squashfs"
        real_sha256 = hashlib.sha256
        for mode, pattern in (("ab", "grew"), ("wb", "changed")):
            path.write_bytes(b"x" * 2_000_000)
            before = manifest.identity(path.stat())
            digest = real_sha256()

            def update(chunk):
                with path.open(mode) as stream:
                    stream.write(b"x")
                digest.update(chunk)

            with mock.patch.object(manifest.hashlib, "sha256") as constructor:
                constructor.return_value.update.side_effect = update
                with self.assertRaisesRegex(ValueError, pattern):
                    manifest.read_asset(path, before)


if __name__ == "__main__":
    unittest.main()
