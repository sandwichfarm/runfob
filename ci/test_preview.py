"""Offline tests for the two-file signing handoff from an unsigned draft."""

import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import runpy
import stat
import sys
import tempfile
import unittest
from unittest import mock


SCRIPT = Path(__file__).resolve().with_name("verify-preview.py")
SPEC = importlib.util.spec_from_file_location("verify_preview", SCRIPT)
preview = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(preview)

VERSION = "0.1.0"
TAG = "v" + VERSION
SHA = "a1" * 20
OTHER = "b2" * 20
REPO = "sandwichfarm/runfob"
BASE = "repos/" + REPO
INDEX, SUMS = "release.json", "SHA256SUMS"


def digest(data):
    return hashlib.sha256(data).hexdigest()


class PreviewTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="runfob preview ")
        self.addCleanup(temp.cleanup)
        self.out = Path(temp.name) / "signing inputs"
        self.repo = REPO
        self.private = True
        self.commit = SHA
        self.drafts = [{"tag_name": TAG, "draft": True, "target_commitish": SHA, "id": 7}]
        self.tags = []
        self.calls = []
        self.downloads = []
        self.status = 0
        self.transform = lambda name, data: data
        self.on_second_check = lambda: None
        self.checks = 0
        root = Path(temp.name) / "assets"
        root.mkdir()
        for name in preview.manifest.IDS:
            path = root / ("efi.img" if name == "efi" else name + ".squashfs")
            data = name.encode().ljust(512, b"\0")
            path.write_bytes(data)
            item = dict(id=name, filename=path.name, version="1", bytes=len(data),
                        label="", sha256=digest(data))
            (root / (name + ".json")).write_text(json.dumps(item))
        for name in (*preview.installer.ASSETS, "get", "ps", "runfob-crates.tar.gz",
                     "runfob-sources-001.tar", "runfob-sources-002.tar", "other+asset.tsv"):
            (root / name).write_bytes(b"fixture")
        (root / "node.sources.tsv").touch()
        preview.manifest.build(VERSION, root)
        self.data = {p.name: p.read_bytes() for p in root.iterdir()}
        built = self.data[SUMS]
        self.refresh()
        self.assertEqual(self.data[SUMS], built)

        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(mock.patch.dict(os.environ, {"GH_TOKEN": "fixture",
                                                          "RUNFOB_SIGNING_KEY": "unrelated"}, clear=True))
        stack.enter_context(mock.patch.object(preview.gh, "run", side_effect=self.api))
        stack.enter_context(mock.patch.object(preview.subprocess, "Popen", side_effect=self.open_stream))
        stack.enter_context(contextlib.redirect_stdout(io.StringIO()))

    def refresh(self):
        rows = [f"{digest(data)}  {name}\n" for name, data in sorted(self.data.items()) if name != SUMS]
        self.data[SUMS] = "".join(rows).encode("ascii")
        self.trusted = digest(self.data[SUMS])
        self.records = [
            {"id": 100 + i, "name": name, "state": "uploaded", "size": len(data),
             "digest": "sha256:" + digest(data), "url": "https://untrusted.invalid/"}
            for i, (name, data) in enumerate(self.data.items())
        ]

    def record(self, name):
        return next(item for item in self.records if item["name"] == name)

    def guard(self, cmd):
        self.assertEqual(tuple(cmd[:6]), ("gh", "api", "--hostname", "github.com",
                                          "-H", "X-GitHub-Api-Version: 2026-03-10"))
        self.assertNotIn("--method", cmd)
        self.assertNotIn("fixture", cmd)
        self.calls.append(cmd[6])
        return cmd[6]

    def api(self, cmd, _description):
        path = self.guard(cmd)
        if path == BASE:
            body = {"full_name": self.repo, "private": self.private}
        elif path == f"{BASE}/git/commits/{SHA}":
            body = {"sha": self.commit}
        elif path == f"{BASE}/git/matching-refs/tags/{TAG}":
            body = self.tags
        elif path == f"{BASE}/releases?per_page=100":
            body = [[], self.drafts]
        elif path == f"{BASE}/releases/7/assets?per_page=100":
            self.checks += 1
            if self.checks == 2:
                self.on_second_check()
            body = [self.records[:2], self.records[2:]]
        else:
            self.fail(f"Unexpected API path {path}")
        flags = ("--paginate", "--slurp") if "?per_page" in path else ()
        self.assertEqual(tuple(cmd[7:]), flags)
        return json.dumps(body).encode()

    def open_stream(self, cmd, **kwargs):
        path = self.guard(cmd)
        self.assertEqual(tuple(cmd[7:]), ("-H", "Accept: application/octet-stream"))
        self.assertEqual(kwargs["env"]["GH_TOKEN"], "fixture")
        self.assertNotIn("RUNFOB_SIGNING_KEY", kwargs["env"])
        self.assertFalse(kwargs.get("shell"))
        self.assertEqual(kwargs["stderr"], preview.subprocess.DEVNULL)
        self.assertEqual(kwargs["stdin"], preview.subprocess.DEVNULL)
        item = next(row for row in self.records if path == f"{BASE}/releases/assets/{row['id']}")
        name = item["name"]
        self.assertIn(name, (INDEX, SUMS))
        self.downloads.append(name)
        child = mock.MagicMock()
        child.__enter__.return_value = child
        child.stdout = io.BytesIO(self.transform(name, self.data[name]))
        child.wait.return_value = self.status
        child.poll.return_value = None
        return child

    def verify(self):
        preview.verify(VERSION, SHA, self.trusted, self.out)

    def fails(self, message):
        with self.assertRaisesRegex((preview.gh.PublishError, ValueError), message):
            self.verify()
        self.assertFalse(self.out.exists())

    def test_only_the_two_authenticated_documents_reach_signing(self):
        preview.main(["--version", VERSION, "--commit", SHA.upper(),
                      "--digest", self.trusted, "--out", str(self.out)])
        self.assertEqual(self.downloads, [SUMS, INDEX])
        self.assertEqual(self.checks, 2)
        self.assertEqual(self.calls.count(BASE), 2)
        self.assertEqual(self.calls.count(f"{BASE}/releases?per_page=100"), 2)
        self.assertEqual(self.calls.count(f"{BASE}/git/matching-refs/tags/{TAG}"), 2)
        self.assertEqual(stat.S_IMODE(self.out.stat().st_mode), 0o700)
        self.assertEqual({p.name for p in self.out.iterdir()}, {INDEX, SUMS})
        for name in (INDEX, SUMS):
            path = self.out / name
            self.assertEqual(path.read_bytes(), self.data[name])
            self.assertEqual(stat.S_IMODE(path.stat().st_mode), 0o600)

    def test_invalid_cli_and_output_paths_are_rejected_before_fetching(self):
        for version, commit, trust in [(TAG, SHA, self.trusted), (VERSION, SHA[:12], self.trusted),
                                       (VERSION, SHA, self.trusted.upper()), (VERSION, SHA, "x" * 64)]:
            with self.assertRaises(preview.gh.PublishError):
                preview.verify(version, commit, trust, self.out)
        self.out.mkdir()
        with self.assertRaisesRegex(preview.gh.PublishError, "new signing"):
            self.verify()
        self.out.rmdir()
        self.out.symlink_to(self.out.parent / "dangling")
        with self.assertRaisesRegex(preview.gh.PublishError, "new signing"):
            self.verify()
        self.out.unlink()
        with mock.patch.dict(os.environ, {}, clear=True):
            self.fails("GH_TOKEN")
            argv = [str(SCRIPT), "--version", VERSION, "--commit", SHA,
                    "--digest", self.trusted, "--out", str(self.out)]
            with mock.patch.object(sys, "argv", argv), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as result:
                    runpy.run_path(str(SCRIPT), run_name="__main__")
            self.assertEqual(result.exception.code, 2)
        self.assertFalse(self.calls)

    def test_repository_visibility_and_commit_must_match(self):
        with mock.patch.object(preview.gh, "run", return_value=b"not JSON"):
            self.fails("repository response")
        self.repo = "other/runfob"
        self.fails("repository")
        self.repo = REPO
        self.private = False
        self.fails("private")
        self.private = True
        self.commit = OTHER
        self.fails("commit")
        self.commit = SHA
        self.drafts[0]["target_commitish"] = OTHER
        self.fails("tested commit")
        self.drafts[0].update(target_commitish=SHA, draft=False)
        self.fails("published release")
        self.drafts.clear()
        self.fails("push access")
        self.assertFalse(self.downloads)

    def test_even_an_authenticated_checksum_list_requires_the_entire_build(self):
        for name in sorted(preview.REQUIRED - {SUMS}):
            with self.subTest(asset=name):
                data = self.data.pop(name)
                self.refresh()
                self.fails("Missing or empty")
                self.data[name] = data
        self.data["get"] = b""
        self.refresh()
        self.fails("Missing or empty")
        self.assertFalse(self.downloads)

    def test_requires_contiguous_nonempty_source_archives(self):
        del self.data["runfob-sources-001.tar"]
        self.refresh()
        self.fails("source archives")
        del self.data["runfob-sources-002.tar"]
        self.refresh()
        self.fails("source archives")
        self.data["runfob-sources-001.tar"] = b""
        self.refresh()
        self.fails("source archives")

    def test_rejects_signatures_duplicate_names_and_invalid_asset_metadata(self):
        for update in ({"name": "release.json.sig"}, {"name": "SHA256SUMS.SIG"},
                       {"name": "../get"}, {"name": "GET"}, {"name": "get"},
                       {"id": self.record("get")["id"]}, {"id": 0}, {"size": -1},
                       {"size": 2**31}, {"size": False}, {"state": "starter"},
                       {"digest": None}, {"digest": "sha256:" + "F" * 64}):
            with self.subTest(update=update):
                self.refresh()
                self.record("ps").update(update)
                self.fails("Invalid")
        self.assertFalse(self.downloads)

    def test_rejects_incomplete_oversized_or_untrusted_inventory_before_download(self):
        for name, size in [(SUMS, 1024 * 1024 + 1), (INDEX, 65537)]:
            self.refresh()
            self.record(name)["size"] = size
            self.fails("size limit")
        self.refresh()
        self.trusted = "0" * 64
        self.fails("trusted build digest")
        self.refresh()
        self.record("ps")["digest"] = "sha256:" + "a" * 64
        self.fails("trusted build digest")
        self.refresh()
        self.records.remove(self.record("other+asset.tsv"))
        self.fails("trusted build digest")
        self.refresh()
        self.record(SUMS)["size"] += 1
        self.fails("trusted build digest")
        self.assertFalse(self.downloads)

    def test_downloads_are_bounded_and_checked_before_use(self):
        for name in (SUMS, INDEX):
            for corrupt in (lambda data: data[:-1], lambda data: data + b"x",
                            lambda data: b"!" + data[1:]):
                self.transform = lambda asset, data: corrupt(data) if asset == name else data
                self.fails("Incorrect bytes")
        self.transform = lambda name, data: data
        self.status = 1
        self.fails("Failed to download")
        with mock.patch.object(preview, "download", return_value=b"other checksum list"):
            self.fails("differs from the draft inventory")

    def test_rejects_malformed_noncanonical_or_wrong_release_metadata(self):
        original = self.data[INDEX]
        for bad in (b"\xff", b"{bad", b'{"version":"dup",' + original[1:]):
            self.data[INDEX] = bad
            self.refresh()
            self.fails("Invalid release JSON")
        self.data[INDEX] = original + b"\n"
        self.refresh()
        self.fails("canonical")
        for changes in ({"schema": True}, {"extra": 0}, {"version": "0.1.1"},
                        {"components": []}, {"components": "strings"}):
            self.data[INDEX] = json.dumps({**json.loads(original), **changes}).encode()
            self.refresh()
            self.fails("schema")
        for changes in ({"id": "host"}, {"bytes": True}, {"filename": "../efi.img"},
                        {"sha256": "b" * 64}, {"label": "not valid"}):
            document = json.loads(original)
            document["components"][0].update(changes)
            self.data[INDEX] = json.dumps(document).encode()
            self.refresh()
            self.fails("efi")

    def test_manifest_sizes_must_match_the_actual_server_inventory(self):
        self.record("worker.squashfs")["size"] += 1
        self.fails("size for worker")

    def test_rechecks_draft_id_asset_ids_and_digest_after_fetch(self):
        for change, message in (
            (lambda: self.record("get").update(id=999), "replaced"),
            (lambda: self.record("get").update(digest="sha256:" + "f" * 64), "digest"),
            (lambda: self.drafts[0].update(id=8), "replaced"),
            (lambda: self.drafts[0].update(draft=False), "published release"),
            (lambda: setattr(self, "private", False), "private"),
            (lambda: self.tags.append({"ref": "refs/tags/" + TAG,
                                       "object": {"type": "commit", "sha": OTHER}}), "tested commit"),
        ):
            self.checks = 0
            self.private = True
            self.refresh()
            self.drafts[0].update(id=7, draft=True)
            self.on_second_check = change
            self.fails(message)

    def test_write_failure_cleans_up_only_new_outputs(self):
        original = os.open
        def fail_second(path, *args):
            if Path(path).name == SUMS:
                raise OSError("no space")
            return original(path, *args)
        with mock.patch.object(os, "open", side_effect=fail_second):
            with self.assertRaisesRegex(OSError, "no space"):
                self.verify()
        self.assertFalse(self.out.exists())


if __name__ == "__main__":
    unittest.main()
