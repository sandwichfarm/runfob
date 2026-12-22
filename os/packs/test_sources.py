"""Offline tests for source package matching, download integrity and distribution."""

import contextlib
import io
import json
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import build
import sources


def record(name="pkgconf", version="1.8.1-4"):
    return f"""Package: {name}
Version: {version}
Build-Depends: gcc
Checksums-Sha256:
 {"1" * 64} 2000 {name}.dsc
 {"2" * 64} 2350 {name}.orig.tar.xz
Directory: pool/main/p/{name}
Section: devel
"""


class SourceTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.work = Path(work.name)

    def test_requirements_deduplicate_and_reject_bad_inputs(self):
        path = self.work / "native.sources.tsv"
        with self.assertRaises(ValueError):
            sources.requirements(path)
        for text in ("", "pkgconf 1.8\n", "a/b\t1.1\n", "foo\t../bad\n"):
            path.write_text(text)
            with self.assertRaises(ValueError):
                sources.requirements(path)
        path.write_text("pkgconf\t1:1.8.1-4\n" * 2)
        self.assertEqual(sources.requirements(path), {("pkgconf", "1:1.8.1-4")})

    def test_missing_inventory_stops_publication(self):
        args = ["sources", "--input", str(self.work), "--out", str(self.work)]
        with (
            patch.object(sys, "argv", args),
            patch.object(sys, "path", sys.path.copy()),
            self.assertRaisesRegex(SystemExit, "missing regular source list"),
        ):
            runpy.run_path(sources.__file__, run_name="__main__")
        self.assertEqual(list(self.work.iterdir()), [])

    def test_sources_index_selects_exact_versions(self):
        lines = "\n".join(
            (
                record("irrelevant"),
                record(version="1.8.1-3"),
                record(),
                record("binutils"),
            )
        )
        wanted = {("pkgconf", "1.8.1-4"), ("binutils", "1.8.1-4")}
        data = dict(
            sources.parse_index(io.StringIO(lines), wanted, "https://mirror.test")
        )
        self.assertEqual(set(data), wanted)
        item = data["pkgconf", "1.8.1-4"]["files"][1]
        self.assertEqual(
            item["url"], "https://mirror.test/pool/main/p/pkgconf/pkgconf.orig.tar.xz"
        )
        self.assertEqual(item["bytes"], 2350)
        self.assertEqual(item["sha256"], "2" * 64)

    def test_source_index_fails_closed(self):
        for text in (
            record().replace("pool/main", "../bad"),
            record().replace(".dsc", ".txt"),
            record().replace("pkgconf.dsc", "../escape"),
            record().replace("1" * 64, "xyz"),
        ):
            with self.assertRaises(ValueError):
                list(
                    sources.parse_index(
                        io.StringIO(text),
                        {("pkgconf", "1.8.1-4")},
                        "https://example.test",
                    )
                )

    def test_apt_uses_private_lists_and_respects_both_mirror_modes(self):
        for snapshot in (build.SNAPSHOT, "live"):
            work = self.work / snapshot
            with patch.object(build, "run") as run:
                self.assertEqual(list(sources.source_indexes(work, snapshot)), [])
            args = run.call_args.args
            self.assertIn("APT::Update::Error-Mode=any", args)
            self.assertIn(f"Dir::State::lists={work}/apt/lists", args)
            lines = (work / "apt/sources.list").read_text().splitlines()
            self.assertIn("trixie-security", lines[1])
            for line in lines:
                self.assertTrue(line.startswith("deb-src ["))
                self.assertIn(
                    "signed-by=/usr/share/keyrings/debian-archive-keyring.gpg", line
                )
                self.assertEqual("check-valid-until=no" in line, snapshot != "live")

    def test_resolver_rejects_missing_or_unreadable_data(self):
        def apt(*args, **kwargs):
            (
                self.work
                / "apt/lists/archive_dists_trixie-security_main_source_Sources.xz"
            ).touch()

        with (
            patch.object(build, "run", side_effect=apt),
            patch.object(subprocess, "Popen") as process,
        ):
            opened = process.return_value.__enter__.return_value
            opened.stdout = io.StringIO(record())
            opened.wait.return_value = 0
            wanted = {("pkgconf", "1.8.1-4")}
            records = sources.resolve(self.work, build.SNAPSHOT, wanted)
            self.assertIn(
                "/debian-security/", records["pkgconf", "1.8.1-4"]["files"][0]["url"]
            )
            with (
                patch.object(sources, "source_indexes", return_value=[]),
                self.assertRaisesRegex(ValueError, "absent"),
            ):
                sources.resolve(self.work, build.SNAPSHOT, wanted)
            opened.stdout = io.StringIO("")
            opened.wait.return_value = 1
            index = (self.work / "apt/lists/test", "https://example.test")
            with (
                patch.object(sources, "source_indexes", return_value=[index]),
                self.assertRaisesRegex(ValueError, "decompress"),
            ):
                sources.resolve(self.work, build.SNAPSHOT, wanted)

    def test_shared_source_conflict(self):
        one = {"path": "debian/source.dsc", "sha256": "1" * 64}
        two = dict(one, sha256="2" * 64)
        with self.assertRaisesRegex(ValueError, "conflicting"):
            sources.group_files({"host": {"packages": [{"files": [one, two]}]}})
        self.assertEqual([p["package"] for p in sources.upstream("rust")], ["rustc"])

    @staticmethod
    def fetch(item, path):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"source" * 1000)

    def test_size_checks_and_archive_splitting(self):
        files = {f"debian/{i}.dsc": {"path": f"debian/{i}.dsc"} for i in range(3)}
        with (
            patch.object(build, "fetch", side_effect=self.fetch),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            with self.assertRaisesRegex(ValueError, "unexpected source size"):
                sources.download({"path": "test.dsc", "bytes": 1}, self.work)
            with self.assertRaisesRegex(ValueError, "exceeds"):
                sources.write_archives(
                    files, self.work, self.work, "parts", limit=20_000
                )
            sources.write_archives(files, self.work, self.work, "parts", limit=30_000)
        self.assertEqual(len(list(self.work.glob("*.tar"))), 3)
        for name, item in files.items():
            dest = self.work / item["archive"]
            self.assertLess(dest.stat().st_size, 30_000)
            with tarfile.open(dest) as archive:
                self.assertEqual(archive.getnames(), [name])
                self.assertEqual(archive.extractfile(name).read(), b"source" * 1000)

    def test_single_pack_publication(self):
        (self.work / "node.sources.tsv").touch()
        output = self.work / "out"
        args = [
            "sources",
            "--input",
            str(self.work),
            "--out",
            str(output),
            "--only",
            "node",
        ]
        with (
            patch.object(sys, "argv", args),
            patch.object(build, "fetch", side_effect=self.fetch),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            sources.main()
        manifest = json.loads((output / "node.sources.json").read_text())
        self.assertEqual(manifest["id"], "node")
        self.assertEqual(len(manifest["packages"]), 3)
        for package in manifest["packages"]:
            file = package["files"][0]
            self.assertEqual(file["bytes"], 6000)
            self.assertTrue((output / file["archive"]).exists())
        with (
            patch.object(sys, "argv", [*args[:-1], "node,node"]),
            contextlib.redirect_stderr(io.StringIO()),
            self.assertRaises(SystemExit),
        ):
            sources.main()
