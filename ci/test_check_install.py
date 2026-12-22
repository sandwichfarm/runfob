"""Offline tests for the public smoke check. Only temporary release keys are used."""
import contextlib
import hashlib
import importlib.util
import io
import itertools
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch


spec = importlib.util.spec_from_file_location("check_install", Path(__file__).with_name("check_install.py"))
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)

VERSION = "3.2.1"
ASSET = "runfob-x86_64-unknown-linux-musl"
WINDOWS = "runfob-x86_64-pc-windows-gnu.exe"
CLI = b"""#!/bin/sh
set -eu
case "$1" in
    --version) echo 'runfob 3.2.1' ;;
    plan) echo "Worker limit  $7"; echo "(123 bytes minimum)" ;;
    *) exit 99 ;;
esac
"""
SCRIPT = b"""set -eu
test ! -t 0
test ! -t 1
test ! -t 2
test "$PWD" = "$HOME"
mkdir -p "$HOME/.local/bin"
dest="$HOME/.local/bin/runfob"
if [ ! -e "$dest" ]; then
    cat > "$dest" <<'END'
""" + CLI + b"""END
    chmod 700 "$dest"
fi
echo "runfob 3.2.1 verified at $dest"
"""


def digest(data):
    return hashlib.sha256(data).hexdigest()


def plans():
    tools = ("node", "python", "rust", "native")
    rows = []
    for flags in itertools.product((True, False), repeat=4):
        names = [name for name, enabled in zip(tools, flags) if enabled]
        selected = ",".join(names) or "none"
        for mode, workers in itertools.product(("preload", "download"), ("auto", "1", "2", "4")):
            rows.append({
                "tools": names, "delivery": mode, "workers": workers,
                "command": f"runfob setup --tools {selected} --delivery {mode} --workers {workers}",
                "downloadPerBootBytes": 1 + len(names) if mode == "download" else 0,
                "onUsbBytes": 123,
            })
    return json.dumps({
        "version": 1, "releaseVersion": VERSION, "runnerVersion": "1",
        "toolkitVersions": dict.fromkeys(tools, "1"), "plans": rows,
    }).encode()


class PublicInstall(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.out = self.root / "output dir"
        self.log = self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.enterContext(patch.dict(os.environ, {
            "GH_TOKEN": "fixture", "GITHUB_TOKEN": "fixture", "RUNFOB_USE_GH": "1",
            "CURL_HOME": "unsafe", "BASH_ENV": "unsafe", "HTTPS_PROXY": "unsafe",
        }))

    def test_native_assets(self):
        for system, arch, expected in [
            ("Linux", "x86_64", ASSET), ("Linux", "aarch64", "runfob-aarch64-unknown-linux-musl"),
            ("Darwin", "arm64", "runfob-aarch64-apple-darwin"),
            ("Darwin", "x86_64", "runfob-x86_64-apple-darwin"), ("Windows", "AMD64", WINDOWS),
        ]:
            self.assertEqual(checker.native_asset(system, arch), expected)
        for system, arch in (("Windows", "ARM64"), ("Linux", "i386"), ("FreeBSD", "amd64")):
            with self.assertRaises(ValueError):
                checker.native_asset(system, arch)

    def test_existing_directory_refused_before_download(self):
        self.out.mkdir()
        with patch.object(checker, "download") as fetch, self.assertRaises(FileExistsError):
            checker.check(self.out)
        fetch.assert_not_called()

    def test_workspace_version_is_required_and_safe_in_a_url(self):
        source = self.root / "Cargo.toml"
        with patch.object(checker, "ROOT", self.root):
            source.write_text('[workspace.package]\nversion = "1.0.0-rc.3"\n')
            self.assertEqual(checker.workspace_version(), "1.0.0-rc.3")
            for entry in ("", 'version = "0.1.0/../latest"', 'version = "v0.1.0"', "version = 1"):
                source.write_text("[workspace.package]\n" + entry)
                with self.assertRaisesRegex(ValueError, "workspace release version"):
                    checker.workspace_version()

    def test_downloads_ignore_curl_configuration_and_credentials(self):
        env = checker.isolated_environment(self.root)
        with patch.object(subprocess, "run") as process:
            process.return_value.stdout = b"signed bytes"
            self.assertEqual(checker.download(env, checker.SITE + "/get"), b"signed bytes")
        command = process.call_args.args[0]
        self.assertIn(command[0], ("curl", "curl.exe"))
        self.assertEqual(command[1], "-q")
        self.assertEqual(command.count("=https"), 2)
        options = process.call_args.kwargs
        self.assertEqual(options["stdin"], subprocess.DEVNULL)
        self.assertEqual(options["cwd"], str(self.root))
        for key in ("GH_TOKEN", "GITHUB_TOKEN", "RUNFOB_USE_GH", "CURL_HOME", "BASH_ENV", "HTTPS_PROXY"):
            self.assertNotIn(key, options["env"])
        self.assertEqual(options["env"]["HOME"], str(self.root))
        self.assertTrue(Path(options["env"]["LOCALAPPDATA"]).is_relative_to(self.root))

    def test_download_errors_include_the_failing_url(self):
        env = checker.isolated_environment(self.root)
        url = checker.SITE + "/get"
        with patch.object(subprocess, "run") as process:
            process.return_value.stdout = b""
            with self.assertRaisesRegex(ValueError, "Empty download.*runfob.sandwich.farm/get"):
                checker.download(env, url)
            process.side_effect = subprocess.TimeoutExpired("curl", 5)
            with self.assertRaisesRegex(RuntimeError, "/get timed out"):
                checker.download(env, url)
            process.side_effect = subprocess.CalledProcessError(22, "curl", stderr=b"HTTP 404")
            with self.assertRaisesRegex(RuntimeError, "/get failed.*HTTP 404"):
                checker.download(env, url)

    def test_malformed_and_ambiguous_checksums_refused(self):
        row = digest(SCRIPT).encode() + b"  get\n"
        for data in (b"not a checksum\n", row + row, row + row.replace(b"get", b"Get"),
                     row.replace(b"get", b"../get"), row[1:]):
            with self.assertRaises(ValueError):
                checker.checksums(data)

    def signed_fixture(self, *, manifest_version=VERSION, manifest_digest=None):
        key, public = self.root / "key", self.root / "pub"
        subprocess.run(["openssl", "genpkey", "-algorithm", "Ed25519", "-out", key], check=True)
        subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-out", public], check=True)
        manifest = json.dumps({
            "schema": 1, "version": manifest_version, "components": [
                {"id": name, "version": "1", "bytes": 1}
                for name in ("worker", "node", "python", "rust", "native")
            ],
        }).encode()
        sums = (f"{digest(SCRIPT)}  get\n{digest(CLI)}  {ASSET}\n"
                f"{manifest_digest or digest(manifest)}  release.json\n")
        base = f"{checker.RELEASES}/v{VERSION}/"
        files = {f"{checker.SITE}/get": SCRIPT, f"{checker.SITE}/{checker.PLANS}": plans()}
        for name, data in (("release.json", manifest), ("SHA256SUMS", sums.encode())):
            path = self.root / name
            path.write_bytes(data)
            files[base + name] = data
            files[base + name + ".sig"] = subprocess.check_output([
                "openssl", "pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", path,
            ])
        self.enterContext(patch.object(checker, "PUBLIC_KEY", public))
        self.enterContext(patch.object(checker, "workspace_version", return_value=VERSION))
        self.enterContext(patch.object(checker, "native_asset", return_value=ASSET))
        self.enterContext(patch.object(checker, "download", side_effect=lambda env, url: files[url]))
        return files

    @unittest.skipIf(os.name == "nt", "Executes a POSIX shell fixture")
    def test_two_redirected_installs_and_128_real_plan_subprocesses(self):
        files = self.signed_fixture()
        checker.check(self.out)
        self.assertEqual({p.name for p in self.out.iterdir()}, {"release", "cli", "public"})
        self.assertEqual((self.out / "cli").read_bytes(), CLI)
        self.assertTrue(os.access(self.out / "cli", os.X_OK))
        self.assertEqual((self.out / "public" / checker.PLANS).read_bytes(), plans())
        for name in ("release.json", "release.json.sig", "SHA256SUMS", "SHA256SUMS.sig"):
            data = files[f"{checker.RELEASES}/v{VERSION}/{name}"]
            self.assertEqual((self.out / "release" / name).read_bytes(), data)
        for message in ("Fresh /get", "Repeat /get", "Verified 128 USB plans"):
            self.assertIn(message, self.log.getvalue())

    def test_either_bad_signature_blocks_installation(self):
        files = self.signed_fixture()
        for name in ("release.json", "SHA256SUMS"):
            url = f"{checker.RELEASES}/v{VERSION}/{name}.sig"
            with self.subTest(name=name), patch.dict(files, {url: bytes(64)}):
                with patch.object(checker, "install") as install, self.assertRaisesRegex(
                    RuntimeError, f"Verify {name} signature"
                ):
                    checker.check(self.out / name)
                install.assert_not_called()

    def test_validly_signed_old_release_refused(self):
        self.signed_fixture(manifest_version="3.2.0")
        with self.assertRaisesRegex(ValueError, "schema 1"):
            checker.check(self.out)

    def test_inconsistent_signed_indexes_refused(self):
        self.signed_fixture(manifest_digest="0" * 64)
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch for release.json"):
            checker.check(self.out)

    def test_installers_and_binary_pin_checked_before_execution(self):
        env = checker.isolated_environment(self.root)
        for script, binary in (("get", ASSET), ("ps", WINDOWS)):
            for hashes in ({}, {script: digest(b"tampered")}, {script: digest(SCRIPT)}):
                with self.subTest(script=script, hashes=hashes), patch.object(checker, "run") as run:
                    with patch.object(checker, "download", return_value=SCRIPT), self.assertRaises(ValueError):
                        checker.install(env, VERSION, binary, hashes)
                    run.assert_not_called()

    def test_missing_success_marker_and_unverified_fresh_binary_block_version_command(self):
        env = checker.isolated_environment(self.root)
        dest = self.root / ".local/bin/runfob"
        dest.parent.mkdir(parents=True)
        dest.write_bytes(b"tampered")
        hashes = {"get": digest(SCRIPT), ASSET: digest(CLI)}
        with patch.object(checker, "download", return_value=SCRIPT):
            for output, reason in [(b"", "did not report success"),
                                   (b"runfob 3.2.1 verified at destination", "SHA-256 mismatch")]:
                with patch.object(checker, "run", return_value=output) as run:
                    with self.assertRaisesRegex(ValueError, reason):
                        checker.install(env, VERSION, ASSET, hashes)
                    run.assert_called_once()

    @unittest.skipIf(os.name == "nt", "Symlinks require Windows developer privileges")
    def test_linked_binary_refused_even_when_bytes_match(self):
        env = checker.isolated_environment(self.root)
        dest = self.root / ".local/bin/runfob"
        dest.parent.mkdir(parents=True)
        (self.root / "external").write_bytes(CLI)
        dest.symlink_to(self.root / "external")
        with patch.object(checker, "download", return_value=SCRIPT):
            with patch.object(checker, "run", return_value=b"runfob 3.2.1 verified at destination") as run:
                with self.assertRaisesRegex(ValueError, "regular installed executable"):
                    checker.install(env, VERSION, ASSET, {"get": digest(SCRIPT), ASSET: digest(CLI)})
                run.assert_called_once()

    def test_windows_piped_install_and_second_run_verification(self):
        env = checker.isolated_environment(self.root)
        dest = Path(env["LOCALAPPDATA"]) / "runfob/runfob.exe"
        dest.parent.mkdir()
        hashes = {"ps": digest(SCRIPT), WINDOWS: digest(CLI)}
        for failure, expected in (("", 2), ("corrupt", 1), ("version", 2), ("rewrite", 2)):
            calls = []

            def execute(env, operation, command, **options):
                if command == [dest, "--version"]:
                    calls.append("version")
                    return b"wrong" if failure == "version" and len(calls) == 4 else b"runfob 3.2.1\r\n"
                self.assertEqual(command, ["pwsh", "-NoLogo", "-NoProfile", "-NonInteractive", "-"])
                self.assertEqual(options["payload"], SCRIPT)
                if not calls:
                    dest.write_bytes(CLI)
                elif failure == "corrupt":
                    dest.write_bytes(b"tampered")
                elif failure == "rewrite":
                    os.utime(dest, (1000000000, 1000000000))
                calls.append("installer")
                return b"runfob 3.2.1 verified at destination"

            with self.subTest(failure=failure), patch.object(checker, "run", side_effect=execute):
                with patch.object(checker, "download", return_value=SCRIPT) as fetch:
                    if failure:
                        with self.assertRaises(ValueError):
                            checker.install(env, VERSION, WINDOWS, hashes)
                    else:
                        self.assertEqual(checker.install(env, VERSION, WINDOWS, hashes), dest)
                    fetch.assert_called_once_with(env, checker.SITE + "/ps")
                self.assertEqual(calls.count("installer"), 2)
                self.assertEqual(calls.count("version"), expected)
