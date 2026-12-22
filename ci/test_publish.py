"""Offline publisher contract tests. The only real child is manifest.py."""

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
    from . import manifest, publish
else:
    import manifest
    import publish


VERSION = "0.1.0"
TAG = "v" + VERSION
SHA = "a1" * 20
OTHER = "b2" * 20
ROOT = "repos/sandwichfarm/runfob/"


def ref(commit=SHA, kind="commit", tag=TAG):
    return {"ref": "refs/tags/" + tag, "object": {"type": kind, "sha": commit}}


def record(name, data, asset_id):
    return {"id": asset_id, "name": name, "state": "uploaded", "size": len(data),
            "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
            "url": "https://invalid.example/never-follow"}


class Download:
    def __init__(self, data, status):
        self.stdout = io.BytesIO(data)
        self.status = status
        self.done = False
        self.killed = False

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stdout.close()

    def wait(self):
        self.done = True
        return self.status

    def poll(self):
        return self.status if self.done else None

    def kill(self):
        self.killed = True


class OfflineGitHub:
    """Replace the subprocess module inside publish, including binary reads."""

    SubprocessError = subprocess.SubprocessError
    DEVNULL = subprocess.DEVNULL
    PIPE = subprocess.PIPE

    def __init__(self):
        self.calls = []
        self.refs = []
        self.tags = {}
        self.releases = []
        self.records = []
        self.blobs = {}
        self.uploads = []
        self.downloads = []
        self.streams = []
        self.patches = []
        self.fail_uploads = 0
        self.lost_reply = False
        self.fail_signature = False
        self.fail_path = None
        self.commit = SHA
        self.raw = True
        self.corrupt = lambda data: data
        self.status = 0
        self.on_read = lambda: None
        self.on_upload = lambda: None
        self.on_publish = lambda: None
        self.skip_upload = False

    def draft(self, **overrides):
        row = dict(id=19, tag_name=TAG, target_commitish=SHA, draft=True)
        row.update(overrides)
        self.releases.append(row)
        return row

    def attach(self, name, data):
        asset = record(name, data, 100 + len(self.records))
        self.records.append(asset)
        self.blobs[asset["id"]] = data

    def guard(self, cmd, options):
        self.calls.append(cmd)
        assert not options.get("shell")
        assert options["stdin"] == subprocess.DEVNULL
        assert options["stderr"] == subprocess.DEVNULL
        assert options["stdout"] == subprocess.PIPE
        env = options["env"]
        assert "UNRELATED_KEY" not in env and "GH_DEBUG" not in env
        assert all("synthetic-token" not in str(arg) for arg in cmd)
        if cmd[0] == "gh":
            assert env["GH_TOKEN"] == "synthetic-token"
            assert env["GH_PROMPT_DISABLED"] == "1"
            assert env["GH_HOST"] == "github.com" and env["GH_REPO"] == "sandwichfarm/runfob"
        else:
            assert "GH_TOKEN" not in env and "GITHUB_TOKEN" not in env

    def run(self, cmd, **options):
        self.guard(cmd, options)
        assert options["check"] and 0 < options["timeout"] <= 3600
        if cmd[0] == sys.executable:
            assert tuple(cmd[:3]) == (sys.executable, "-I", str(publish.HERE / "manifest.py"))
            assert cmd[-1] == "--verify"
            return subprocess.run(cmd, **options)
        if cmd[0] == "openssl":
            assert tuple(cmd[:7]) == ("openssl", "pkeyutl", "-verify", "-rawin", "-pubin",
                                      "-inkey", str(publish.HERE.parent / "signing/release.pub"))
            assert cmd[7] == "-in" and cmd[9] == "-sigfile" and cmd[10] == cmd[8] + ".sig"
            if self.fail_signature:
                raise subprocess.CalledProcessError(1, cmd)
            body = b""
        elif tuple(cmd[:2]) == ("gh", "release"):
            assert cmd[cmd.index("--repo") + 1] == "github.com/sandwichfarm/runfob"
            assert "--clobber" not in cmd
            if cmd[2] == "create":
                assert "--draft" in cmd and cmd[cmd.index("--target") + 1] == SHA
                assert cmd[cmd.index("--notes-file") + 1] == str(publish.NOTES)
                self.draft(tag_name=cmd[3])
            else:
                assert cmd[2] == "upload" and cmd[-2] == "--" and self.releases[0]["draft"]
                name = cmd[-1]
                assert all(item["name"] != name for item in self.records)
                self.uploads.append(name)
                if self.fail_uploads:
                    self.fail_uploads -= 1
                    raise subprocess.TimeoutExpired(cmd, 3600)
                if not self.skip_upload:
                    self.attach(name, (options["cwd"] / name).read_bytes())
                self.on_upload()
                if self.lost_reply:
                    self.lost_reply = False
                    raise subprocess.CalledProcessError(1, cmd, stderr=b"private remote response")
            body = b"ignored"
        elif tuple(cmd) == ("gh", "api", "--help"):
            body = b"--allow-escape-sequences" if self.raw else b""
        else:
            body = json.dumps(self.api(cmd)).encode()
        return subprocess.CompletedProcess(cmd, 0, stdout=body)

    @staticmethod
    def path(cmd):
        assert tuple(cmd[:4]) == ("gh", "api", "--hostname", "github.com")
        assert cmd[6].startswith(ROOT)
        return cmd[6][len(ROOT):]

    def api(self, cmd):
        path = self.path(cmd)
        if path == self.fail_path:
            raise subprocess.CalledProcessError(1, cmd, stderr=b"secret-body")
        if path == "git/commits/" + SHA:
            return {"sha": self.commit}
        if path.startswith("git/matching-refs/tags/"):
            return self.refs
        if path.startswith("git/tags/"):
            return self.tags[path.split("/")[-1]]
        if "?per_page=100" in path:
            assert "--paginate" in cmd and "--slurp" in cmd
            if path == "releases?per_page=100":
                return [[], self.releases]
            assert path == "releases/19/assets?per_page=100"
            return [self.records[:2], self.records[2:]]
        assert path == "releases/19"
        row = self.releases[0]
        if "--method" in cmd:
            assert cmd[cmd.index("--method") + 1] == "PATCH"
            assert "draft=false" in cmd and f"target_commitish={SHA}" in cmd
            assert f"tag_name={row['tag_name']}" in cmd
            assert f"body=@{publish.NOTES}" in cmd
            self.patches.append(cmd)
            row["draft"] = False
            self.refs = [ref(tag=row["tag_name"])]
            self.on_publish()
        return row

    def Popen(self, cmd, **options):
        self.guard(cmd, options)
        path = self.path(cmd)
        assert path.startswith("releases/assets/") and "Accept: application/octet-stream" in cmd
        assert ("--allow-escape-sequences" in cmd) == self.raw
        asset_id = int(path.split("/")[-1])
        self.downloads.append(asset_id)
        data = self.corrupt(self.blobs[asset_id])
        self.on_read()
        stream = Download(data, self.status)
        self.streams.append(stream)
        return stream


class PublisherTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="runfob release # ")
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name) / "assets"
        self.directory.mkdir()
        self.notes = Path(temp.name) / "release-notes.md"
        self.notes.write_text("Hardware and limits\n")
        for name in manifest.IDS:
            filename = "efi.img" if name == "efi" else name + ".squashfs"
            content = name.encode().ljust(512, b"\0")
            (self.directory / filename).write_bytes(content)
            item = dict(id=name, version="1", bytes=len(content), filename=filename,
                        sha256=hashlib.sha256(content).hexdigest(), label="")
            (self.directory / (name + ".json")).write_text(json.dumps(item))
        (self.directory / "runfob+source.tar").write_bytes(b"\x00\x1b\xff")
        manifest.build(VERSION, self.directory)
        self.git = OfflineGitHub()
        self.output = io.StringIO()
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        stack.enter_context(mock.patch.dict(os.environ, {
            "GH_TOKEN": "synthetic-token", "GH_DEBUG": "api", "GH_HOST": "wrong.example",
            "GH_REPO": "other/repo", "UNRELATED_KEY": "private",
        }, clear=True))
        stack.enter_context(mock.patch.object(publish, "NOTES", self.notes))
        stack.enter_context(mock.patch.object(publish, "subprocess", self.git))
        # subprocess also calls time.sleep while waiting for manifest.py. Only
        # count the publisher's retry delays, even on a busy test machine.
        self.sleep = stack.enter_context(mock.patch.object(publish, "time")).sleep
        stack.enter_context(contextlib.redirect_stdout(self.output))

    def sign(self):
        for name in publish.SIGNATURES:
            (self.directory / name).write_bytes(b"fixture".ljust(64, b"\x00"))

    def stage(self, **kwargs):
        publish.publish(self.directory, VERSION, SHA, **kwargs)

    def test_unsigned_then_signed_then_publish_rechecks_existing_assets(self):
        self.stage(unsigned=True)
        unsigned = {p.name for p in self.directory.iterdir()}
        self.assertEqual(set(self.git.uploads), unsigned)
        self.assertEqual(set(self.git.downloads), set(self.git.blobs))
        self.assertTrue(self.git.releases[0]["draft"])
        self.assertFalse(self.git.patches)
        self.sign()
        self.git.downloads.clear()
        self.stage()
        self.assertEqual(set(self.git.uploads[len(unsigned):]), publish.SIGNATURES)
        self.assertEqual(set(self.git.downloads), set(self.git.blobs))
        self.assertEqual(len([c for c in self.git.calls if c[0] == "openssl"]), 2)
        self.assertFalse(self.git.patches)
        self.git.downloads.clear()
        publish.main(["--assets", str(self.directory), "--version", VERSION,
                      "--commit", SHA.upper(), "--publish"])
        self.assertEqual(set(self.git.downloads), set(self.git.blobs))
        self.assertEqual(len(self.git.uploads), len(unsigned) + 2)
        self.assertEqual(len(self.git.patches), 1)
        self.assertFalse(self.git.releases[0]["draft"])
        with self.assertRaisesRegex(publish.PublishError, "published release"):
            self.stage(publish=True)
        self.assertEqual(len(self.git.patches), 1)

    def test_partial_draft_with_annotated_tag_and_multiple_pages(self):
        self.git.raw = False
        self.git.refs = [ref(OTHER, "tag"), ref(OTHER, tag=TAG + "-rc.1")]
        self.git.tags[OTHER] = {"sha": OTHER, "object": ref()["object"]}
        self.git.draft()
        self.git.attach("efi.img", (self.directory / "efi.img").read_bytes())
        self.stage(unsigned=True)
        self.assertNotIn("efi.img", self.git.uploads)
        self.assertEqual(set(self.git.downloads), set(self.git.blobs))
        self.assertFalse(self.git.patches)

    def test_empty_files_are_rejected_before_receiving_a_draft_id(self):
        (self.directory / "node.sources.tsv").write_bytes(b"")
        manifest.build(VERSION, self.directory)
        with self.assertRaisesRegex(publish.PublishError, "nonempty"):
            self.stage(unsigned=True)
        self.assertFalse(self.git.calls)

    def test_release_candidate_waits_for_draft_visibility(self):
        version = "0.1.0-rc.1"
        manifest.build(version, self.directory)
        find = publish.find_release
        misses = [None, None, None]
        with mock.patch.object(publish, "find_release", side_effect=lambda tag: misses.pop() if misses else find(tag)):
            publish.publish(self.directory, version, SHA, unsigned=True)
        creates = [cmd for cmd in self.git.calls if cmd[:3] == ["gh", "release", "create"]]
        self.assertEqual(len(creates), 1)
        self.assertIn("--prerelease", creates[0])
        self.assertEqual(self.sleep.call_args_list, [mock.call(1), mock.call(2)])

    def test_requires_valid_local_metadata_and_detached_signatures_before_network(self):
        for kwargs in ({}, {"publish": True}, {"publish": True, "unsigned": True}):
            with self.assertRaises(publish.PublishError):
                self.stage(**kwargs)
        self.sign()
        with self.assertRaises(publish.PublishError):
            self.stage(unsigned=True)
        path = self.directory / "extra.sig"
        path.write_bytes(b"")
        with self.assertRaises(publish.PublishError):
            self.stage()
        path.unlink()
        (self.directory / "release.json.sig").write_bytes(b"short")
        with self.assertRaisesRegex(publish.PublishError, "64-byte"):
            self.stage()
        self.sign()
        self.git.fail_signature = True
        with self.assertRaises(publish.CommandError):
            self.stage(publish=True)
        (self.directory / "node.squashfs").write_bytes(b"bad")
        with self.assertRaisesRegex(publish.CommandError, "metadata"):
            self.stage()
        self.assertFalse(any(c[0] == "gh" for c in self.git.calls))

    def test_symlinks_changed_inventory_and_bad_checksums_are_rejected(self):
        link = self.directory / "link"
        link.symlink_to(self.directory / "efi.img")
        with self.assertRaises(publish.PublishError):
            self.stage(unsigned=True)
        link.unlink()
        with self.assertRaises(publish.PublishError):
            publish.snapshot(self.notes)
        with mock.patch.object(publish, "run", return_value=b""):
            (self.directory / "SHA256SUMS").write_bytes(b"not a digest\n")
            with self.assertRaisesRegex(publish.PublishError, "checksum record"):
                self.stage(unsigned=True)
            (self.directory / "SHA256SUMS").write_bytes(b"0" * 64 + b"  efi.img\n")
            with self.assertRaisesRegex(publish.PublishError, "changed"):
                self.stage(unsigned=True)
        self.assertFalse(self.git.calls)

    def test_invalid_cli_and_missing_notes_prevent_all_remote_activity(self):
        with self.assertRaisesRegex(publish.PublishError, "commit SHA"):
            publish.publish(self.directory, VERSION, "main", unsigned=True)
        self.notes.unlink()
        with self.assertRaisesRegex(publish.PublishError, "release-notes.md"):
            self.stage(unsigned=True)
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as result:
            publish.main(["--assets", str(self.directory), "--version", VERSION, "--commit", SHA])
        self.assertEqual(result.exception.code, 2)
        self.assertFalse(any(c[0] == "gh" for c in self.git.calls))

    def test_isolated_entrypoint_refuses_unsigned_publication(self):
        argv = [publish.__file__, "--assets", str(self.directory), "--version", VERSION,
                "--commit", SHA, "--publish", "--unsigned"]
        with mock.patch.object(sys, "argv", argv), mock.patch.dict(sys.modules, {"subprocess": self.git}):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as result:
                runpy.run_path(publish.__file__, run_name="__main__")
        self.assertEqual(result.exception.code, 2)
        self.assertFalse(self.git.calls)

    def test_commit_and_draft_must_match_exactly(self):
        self.git.commit = OTHER
        with self.assertRaisesRegex(publish.PublishError, "unavailable"):
            self.stage(unsigned=True)
        self.git.commit = SHA
        for overrides in ({"target_commitish": "main"}, {"target_commitish": OTHER},
                          {"draft": False}, {"draft": None}, {"id": 0}):
            self.git.releases.clear()
            self.git.draft(**overrides)
            with self.assertRaises(publish.PublishError):
                self.stage(unsigned=True)
        self.git.draft()
        with self.assertRaisesRegex(publish.PublishError, "Multiple"):
            self.stage(unsigned=True)
        self.assertFalse(self.git.uploads)
        self.assertFalse(self.git.patches)

    def test_tag_identity_including_cycles_and_missing_tag_after_publication(self):
        for refs in ([{}], [ref(), ref()], [ref(OTHER)], [ref(kind="tree")], [ref("invalid", "tag")]):
            self.git.refs = refs
            with self.assertRaises(publish.PublishError):
                publish.check_tag(TAG, SHA)
        self.git.refs = []
        with self.assertRaises(publish.PublishError):
            publish.check_tag(TAG, SHA, required=True)
        self.git.refs = [ref(OTHER, "tag")]
        self.git.tags[OTHER] = {"sha": SHA}
        with self.assertRaisesRegex(publish.PublishError, "Unexpected annotated"):
            publish.check_tag(TAG, SHA)
        self.git.tags[OTHER] = {"sha": OTHER, "object": self.git.refs[0]["object"]}
        with self.assertRaisesRegex(publish.PublishError, "Invalid annotated"):
            publish.check_tag(TAG, SHA)
        self.assertFalse(self.git.uploads)

    def test_conflicting_existing_assets_are_never_deleted_or_overwritten(self):
        item = record("efi.img", (self.directory / "efi.img").read_bytes(), 8)
        self.git.draft()
        expected = {"efi.img": publish.Asset(512, item["digest"][7:])}
        for override in ({"name": "../wrong"}, {"state": "starter"}, {"digest": None},
                         {"digest": "sha256:" + "a" * 64}, {"size": 513}, {"size": True},
                         {"id": 0}):
            self.git.records = [{**item, **override}]
            with self.assertRaises(publish.PublishError):
                publish.inventory(19, expected)
        self.git.records = [item, item]
        with self.assertRaisesRegex(publish.PublishError, "duplicate"):
            self.stage(unsigned=True)
        self.assertFalse(self.git.uploads)

    def test_ambiguous_upload_failure_reconciles_then_retries_with_a_bound(self):
        self.git.fail_uploads = 1
        self.git.lost_reply = True
        self.stage(unsigned=True)
        self.assertEqual(self.git.uploads.count("SHA256SUMS"), 2)
        self.sleep.assert_called_once_with(1)
        self.assertFalse(self.git.patches)

    def test_persistent_upload_failure_never_publishes(self):
        self.sign()
        self.git.fail_uploads = 4
        with self.assertRaises(publish.CommandError):
            self.stage(publish=True)
        self.assertEqual(self.git.uploads, ["SHA256SUMS"] * 3)
        self.assertEqual(self.sleep.call_args_list, [mock.call(1), mock.call(2)])
        self.assertFalse(self.git.patches)

    def test_failed_inventory_read_never_becomes_a_create_request(self):
        self.git.fail_path = "releases?per_page=100"
        with self.assertRaises(publish.CommandError) as failure:
            self.stage(unsigned=True)
        self.assertNotIn("secret-body", str(failure.exception))
        self.assertFalse(any(c[:2] == ["gh", "release"] for c in self.git.calls))
        for body in (b"{}", b"[]", b"not-json", b"[1]", b"[[1]]", b"[[{}]]"):
            with mock.patch.object(publish, "run", return_value=body):
                with self.assertRaises(publish.PublishError):
                    publish.find_release(TAG)
        with self.assertRaises(publish.PublishError):
            publish.check_release(None, TAG, SHA)

    def test_missing_remote_bytes_and_conflicts_block_publication(self):
        self.sign()
        self.git.skip_upload = True
        with self.assertRaisesRegex(publish.PublishError, "missing assets"):
            self.stage(publish=True)
        self.git.skip_upload = False
        for transform in (lambda data: data[:-1], lambda data: data + b"x",
                          lambda data: b"!" + data[1:]):
            self.git.corrupt = transform
            with self.assertRaisesRegex(publish.PublishError, "Downloaded"):
                self.stage(publish=True)
        self.assertTrue(any(stream.killed for stream in self.git.streams))
        self.git.corrupt = lambda data: data
        self.git.status = 1
        with self.assertRaises(publish.CommandError):
            self.stage(publish=True)
        self.assertFalse(self.git.patches)

    def test_streams_binary_data_across_chunk_boundaries(self):
        content = b"\x00\x1b\xff" * 800_000
        self.git.attach("binary.img", content)
        item = publish.Asset(len(content), hashlib.sha256(content).hexdigest())
        publish.verify_download("binary.img", 100, item, ("--allow-escape-sequences",))
        self.assertTrue(self.git.streams[0].done)

    def test_detects_asset_replacement_after_download(self):
        self.sign()
        def replace():
            self.git.on_read = lambda: None
            self.git.records[0]["id"] = 900
        self.git.on_read = replace
        with self.assertRaisesRegex(publish.PublishError, "changed during"):
            self.stage(publish=True)
        self.assertFalse(self.git.patches)

    def test_detects_local_replacement_before_upload(self):
        self.git.on_upload = lambda: (self.directory / "extra").write_bytes(b"changed")
        with self.assertRaisesRegex(publish.PublishError, "Local files changed"):
            self.stage(unsigned=True)
        self.assertEqual(len(self.git.uploads), 1)

    def test_detects_tag_change_mid_upload_and_asset_change_on_publication(self):
        self.sign()
        self.git.on_upload = lambda: self.git.refs.append(ref(OTHER))
        with self.assertRaisesRegex(publish.PublishError, "tested commit"):
            self.stage(publish=True)
        self.assertEqual(len(self.git.uploads), 1)
        self.assertFalse(self.git.patches)
        self.git.refs = []
        self.git.on_upload = lambda: None
        self.git.on_publish = lambda: self.git.records[0].update(id=999)
        with self.assertRaisesRegex(publish.PublishError, "Published asset IDs"):
            self.stage(publish=True)
        self.assertEqual(len(self.git.patches), 1)

    def test_detects_replaced_draft_or_tag_before_publication(self):
        self.sign()
        self.git.on_read = lambda: self.git.releases[0].update(id=20)
        with self.assertRaisesRegex(publish.PublishError, "replaced"):
            self.stage(publish=True)
        self.git.releases[0].update(id=19)
        self.git.on_read = lambda: self.git.refs.append(ref(OTHER)) if not self.git.refs else None
        with self.assertRaisesRegex(publish.PublishError, "tested commit"):
            self.stage(publish=True)
        self.assertFalse(self.git.patches)


if __name__ == "__main__":
    unittest.main()
