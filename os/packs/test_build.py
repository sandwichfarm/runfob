"""Pack builder checks. No root, network, mount points or host package changes."""

import argparse
import base64
import contextlib
import hashlib
import io
import json
import os
import runpy
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import build


class PackTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.work = Path(work.name)

    def test_selection_rejects_bad_names_and_duplicates(self):
        self.assertEqual(build.selection("rust,node"), ["node", "rust"])
        for value in ("", "worker,", "node,node", "/tmp", "a;touch", "Node"):
            with self.assertRaises(argparse.ArgumentTypeError):
                build.selection(value)

    def test_root_check_precedes_any_output(self):
        dest = self.work / "absent"
        with (
            contextlib.redirect_stderr(io.StringIO()),
            patch.object(sys, "platform", "darwin"),
        ):
            for options in (
                [],
                ["--out", str(dest)],
                ["--out", str(dest), "--check-archives"],
            ):
                with (
                    patch.object(sys, "argv", ["build", *options]),
                    self.assertRaises(SystemExit),
                ):
                    build.main()
        self.assertFalse(dest.exists())

    def test_build_entrypoint_selects_staging_and_handles_errors(self):
        dest = self.work / "packs"
        with (
            patch.object(sys, "argv", ["build", "--only", "node", "--out", str(dest)]),
            patch.object(sys, "platform", "linux"),
            patch.object(os, "geteuid", return_value=0),
            patch.dict(os.environ, {"RUNFOB_SNAPSHOT": "live"}),
            patch.object(build, "build") as action,
        ):
            build.main()
            selected, out, work, stage, snapshot = action.call_args.args
            self.assertEqual((selected, out, snapshot), (["node"], dest, "live"))
            self.assertEqual(stage.parent, dest)
            self.assertFalse(work.exists())
            self.assertFalse(stage.exists())
        with (
            patch.object(sys, "argv", ["build", "--check-archives", "--only", "node"]),
            patch.object(
                subprocess, "run", side_effect=OSError("download unavailable")
            ),
            contextlib.redirect_stdout(io.StringIO()),
            self.assertRaisesRegex(SystemExit, "runfob packs: download unavailable"),
        ):
            runpy.run_path(build.__file__, run_name="__main__")

    def test_snapshots_and_signed_live_mirrors(self):
        main, security = build.repositories(build.SNAPSHOT)
        self.assertIn("snapshot.debian.org/archive/debian/", main)
        self.assertIn("trixie-security", security)
        for repo in [main, security, *build.repositories("live")]:
            self.assertNotIn("trusted=yes", repo)
            self.assertIn(
                "signed-by=/usr/share/keyrings/debian-archive-keyring.gpg", repo
            )
        self.assertNotIn("check-valid-until", build.repositories("live")[0])
        with self.assertRaises(ValueError):
            build.repositories("20261220T000000Z [trusted=yes]")

    def test_lock_gates_all_downloads_and_checks_actual_contents(self):
        self.assertEqual(
            set(build.SOURCES),
            {name for pack in build.BUNDLES.values() for name in pack},
        )
        for pin in build.SOURCES.values():
            for asset in (
                pin,
                *pin.get("licenses", []),
                *([pin["source"]] if "source" in pin else []),
            ):
                self.assertRegex(asset["sha256"], "^[a-f0-9]{64}$")
                self.assertTrue(asset["url"].startswith("https://"))
        path = self.work / "asset"
        path.write_bytes(b"the verified bytes")
        pin = {"url": "https://example.test/tool", "sha256": build.sha256(path)}
        with patch.object(build, "run") as run:
            build.fetch(pin, path)
            self.assertIn("--proto-redir", run.call_args.args)
            for replacements in (
                {"url": "http://example.test"},
                {"sha256": "bad"},
                {"sha256": "0" * 64},
            ):
                with self.assertRaises(ValueError):
                    build.fetch(dict(pin, **replacements), path)

    def test_worker_removes_builder_data_and_unneeded_privileges(self):
        root = self.worker()
        (root / "etc/resolv.conf").symlink_to(self.work / "outside")
        (root / "run").mkdir()
        (root / "run/private").touch()
        (root / "var/tmp").mkdir(parents=True)
        (root / "var/tmp/file").touch()
        (root / "etc/passwd").chmod(0o6755)
        (root / "bin").symlink_to("usr/bin")
        build.prepare_worker(root)
        build.strip_privileges(root)
        for directory in build.MOUNT_POINTS:
            self.assertTrue((root / directory).is_dir())
            self.assertEqual(list((root / directory).iterdir()), [])
        self.assertFalse((root / "etc/resolv.conf").is_symlink())
        self.assertFalse((self.work / "outside").exists())
        self.assertEqual((root / "etc/machine-id").read_bytes(), b"")
        self.assertEqual((root / "etc/passwd").stat().st_mode & 0o7777, 0o755)
        self.assertEqual((root / "var/tmp").stat().st_mode & 0o7777, 0o1777)
        os.mkfifo(root / "fifo")
        with self.assertRaisesRegex(ValueError, "special file"):
            build.strip_privileges(root)

    def test_reject_incompatible_worker(self):
        root = self.worker()
        (root / "work").symlink_to(root / "etc")
        with self.assertRaisesRegex(ValueError, "symlink"):
            build.prepare_worker(root)
        (root / "work").unlink()
        (root / "usr/bin/sudo").touch()
        with self.assertRaisesRegex(ValueError, "sudo"):
            build.prepare_worker(root)
        (root / "etc/passwd").unlink()
        with self.assertRaisesRegex(ValueError, "/etc/passwd"):
            build.prepare_worker(root)

    def worker(self):
        root = self.work / "worker"
        (root / "etc").mkdir(parents=True)
        (root / "usr/bin").mkdir(parents=True)
        (root / "etc/passwd").touch()
        (root / "etc/group").touch()
        return root

    def test_debian_inventory_tracks_source_versions(self):
        items = [
            build.deb_component("liba1", "3.2+b2", "amd64", "liba (3.2)"),
            build.deb_component("liba2", "3.2", "all", "liba"),
            build.deb_component("git", "1:2.5", "amd64"),
        ]
        self.assertIn("git@1%3A2.5", items[-1]["purl"])
        path = self.work / "worker.sources.tsv"
        build.source_list(path, items)
        self.assertEqual(path.read_text(), "git\t1:2.5\nliba\t3.2\n")
        with self.assertRaises(ValueError):
            build.deb_component("bad", "1", "arm64")
        with self.assertRaises(ValueError):
            build.deb_component("bad", "1", "all", "../evil")
        release = build.version("worker", [])
        sbom = build.sbom("worker", release, items, build.SNAPSHOT)
        self.assertEqual(len(items), 3)
        self.assertEqual(sbom["metadata"]["component"]["version"], release)
        self.assertEqual(
            sbom["components"][-1]["hashes"][0]["content"],
            build.SOURCES["runner"]["sha256"],
        )

    def test_metadata_size_limit(self):
        image = self.work / "worker.squashfs"
        image.touch()
        for size in (0, 511, 2**31):
            with image.open("r+b") as stream:
                stream.truncate(size)
            with self.assertRaises(ValueError):
                build.metadata("worker", "2", image)
        image.write_bytes(b"hsqs" * 128)
        info = build.metadata("worker", "2", image)
        self.assertEqual(
            set(info), {"id", "label", "version", "filename", "sha256", "bytes"}
        )
        self.assertEqual(info["sha256"], hashlib.sha256(b"hsqs" * 128).hexdigest())

    def test_inventory_includes_bundled_nuget_and_npm_dependencies(self):
        manifest = self.work / "opt/actions-runner/bin/Runner.Listener.deps.json"
        manifest.parent.mkdir(parents=True)
        digest = base64.b64encode(b"a" * 64).decode()
        libs = {
            "runner/1": {"type": "project"},
            "runtimepack.System/8.0.34": {"type": "runtimepack"},
            "Library/1.2.3": {"type": "package", "sha512": "sha512-" + digest},
        }
        manifest.write_text(json.dumps({"libraries": libs}))
        modules = self.work / "opt/node/lib/node_modules"
        (modules / "unversioned").mkdir(parents=True)
        (modules / "unversioned/package.json").write_text('{"name": "unversioned"}')
        for directory in (
            "@scope/tool",
            "npm/node_modules/@scope/tool",
            "tool/example",
        ):
            path = modules / directory / "package.json"
            path.parent.mkdir(parents=True)
            path.write_text('{"name": "@scope/tool", "version": "2.3.4"}')
        items = {lib["purl"]: lib for lib in build.embedded_components(self.work)}
        self.assertEqual(
            set(items),
            {
                "pkg:npm/%40scope/tool@2.3.4",
                "pkg:nuget/System@8.0.34",
                "pkg:nuget/Library@1.2.3",
            },
        )
        self.assertEqual(
            items["pkg:nuget/Library@1.2.3"]["hashes"][0]["content"], "61" * 64
        )
        libs["Library/1.2.3"]["sha512"] = "sha512-YQ=="
        manifest.write_text(json.dumps({"libraries": libs}))
        with self.assertRaisesRegex(ValueError, "invalid package hash"):
            build.embedded_components(self.work)

    def test_license_archive_is_repeatable_and_does_not_follow_links(self):
        root = self.worker()
        (root / "LICENSE").write_text("public")
        (root / "copyright").symlink_to(self.work / "secret")
        (self.work / "secret").write_text("private")
        copies = [self.work / "licenses.1.gz", self.work / "licenses.2.gz"]
        for output in copies:
            build.license_archive(root, output)
        self.assertEqual(copies[0].read_bytes(), copies[1].read_bytes())
        with tarfile.open(copies[0]) as archive:
            self.assertEqual(archive.getnames(), ["LICENSE"])
            self.assertEqual(archive.extractfile("LICENSE").read(), b"public")

    def test_archive_layout_and_rust_payload(self):
        # A tiny genuine tarball also exercises the platform's installed tar.
        def fetch(pin, path):
            path.parent.mkdir(parents=True, exist_ok=True)
            if "licenses" not in pin and "version" not in pin:
                path.write_bytes(b"notice")
                return
            name = next(key for key, source in build.SOURCES.items() if source is pin)
            payload = {
                "runner": "bin/Runner.Listener",
                "node": "node/bin/node",
                "uv": "uv/uv",
                "pnpm": "package/bin/pnpm.cjs",
                "yarn": "package/bin/yarn.js",
            }.get(name, f"rust/{name}/bin/{name}")
            entries = {payload: b"binary"}
            if name in build.BUNDLES["rust"]:
                entries.update(
                    {"rust/components": name.encode(), "rust/LICENSE-MIT": b"notice"}
                )
            with tarfile.open(path, "w:gz") as archive:
                for filename, data in entries.items():
                    info = tarfile.TarInfo(filename)
                    info.size = len(data)
                    archive.addfile(info, io.BytesIO(data))

        with (
            patch.object(build, "fetch", side_effect=fetch),
            contextlib.redirect_stdout(io.StringIO()),
        ):
            for name in build.BUNDLES:
                build.add_archives(name, self.work / name)
            with patch.object(
                sys, "argv", ["build", "--check-archives", "--only", "node"]
            ):
                build.main()
        for filename in [
            "worker/opt/actions-runner/bin/Runner.Listener",
            "node/opt/node/bin/pnpm",
            "node/opt/node/bin/yarn",
            "python/usr/local/bin/uv",
            "rust/opt/rust/bin/cargo",
        ]:
            self.assertEqual((self.work / filename).read_bytes(), b"binary")
        self.assertTrue(
            (self.work / "rust/usr/share/doc/runfob-rustc/LICENSE-MIT").exists()
        )

    def test_invalid_rust_component(self):
        def fake_unpack(_, extracted):
            extracted.mkdir()
            (extracted / "components").write_text("../outside")

        with (
            patch.object(build, "unpack", side_effect=fake_unpack),
            self.assertRaises(ValueError),
        ):
            build.rust_component(
                self.work / "rust", self.work / "dest", self.work / "doc"
            )

    def test_deb_layers_are_independent(self):
        worker = self.worker()
        cache = worker / "var/cache/apt/archives"
        cache.mkdir(parents=True)
        (cache / "stale.deb").touch()

        def run(*args, **kwargs):
            if args[0] == "unshare":
                self.assertFalse(any(cache.glob("*.deb")))
                self.assertIn("--download-only", args)
                for name in args[args.index("install") + 1 :]:
                    (cache / f"{name}.deb").write_bytes(b"pkg")

        def details(args, **kwargs):
            return f"{args[-1].stem} 1.0 amd64"

        with (
            patch.object(build, "run", side_effect=run),
            patch.object(subprocess, "check_output", side_effect=details),
        ):
            for name in build.EXTRA:
                root = self.work / name
                (root / "usr/bin").mkdir(parents=True)
                if name == "native":
                    (root / "usr/bin/c++").symlink_to("g++-14")
                items = build.deb_layer(name, worker, root)
                self.assertEqual({i["name"] for i in items}, set(build.EXTRA[name]))
                self.assertTrue(
                    (
                        root / "usr/bin" / ("python" if name == "python" else "cc")
                    ).is_symlink()
                )
                if name == "native":
                    self.assertEqual(os.readlink(root / "usr/bin/c++"), "g++-14")
        with (
            patch.object(build, "run"),
            self.assertRaisesRegex(ValueError, "missing packages"),
        ):
            build.deb_layer("rust", worker, root)

    def test_full_build_only_publishes_after_smoke_passes(self):
        self.worker()
        out = self.work / "out"
        stage = self.work / "stage"
        out.mkdir()
        stage.mkdir()
        checks = []

        def run(*args, **kwargs):
            if args[0] == "mksquashfs":
                self.assertIn("-no-xattrs", args)
                self.assertNotIn("SOURCE_DATE_EPOCH", kwargs["env"])
                args[2].write_bytes(b"hsqs" * 128)
            elif args[0] == "unshare":
                checks.extend(args[args.index(self.work) + 1 :])
                self.assertFalse(list(out.iterdir()))

        packages = [build.deb_component("gcc-14", "14.2.0-19", "amd64")]
        with (
            patch.object(build, "run", side_effect=run),
            patch.object(build, "add_archives"),
            patch.object(
                subprocess, "check_output", return_value="python3.13 3.13.5-2 amd64\n"
            ),
            patch.object(build, "deb_layer", return_value=packages),
        ):
            build.build(list(build.BUNDLES), out, self.work, stage, build.SNAPSHOT)
        self.assertEqual(checks, list(build.BUNDLES))
        self.assertEqual(
            json.loads((out / "native.json").read_text())["version"], "14.2.0"
        )
        self.assertEqual(
            json.loads((out / "python.json").read_text())["version"], "3.13.5"
        )
        for name in build.BUNDLES:
            for suffix in (
                "squashfs",
                "json",
                "sources.tsv",
                "sbom.json",
                "licenses.tar.gz",
            ):
                self.assertTrue((out / f"{name}.{suffix}").is_file())
