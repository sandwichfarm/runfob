"""Offline installer tests. All downloads, profiles and install paths are fixtures."""

import hashlib
import os
from pathlib import Path
import platform
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest

from unittest.mock import patch

if __package__:
    from . import generate as builder
else:
    import generate as builder

ASSETS = builder.ASSETS
generate = builder.generate


HERE = Path(__file__).resolve().parent
VERSION = "0.1.0"
RELEASE = "https://github.com/sandwichfarm/runfob/releases/download/v0.1.0/"
WINDOWS = ASSETS[-1]
POWERSHELL = shutil.which("pwsh")
WINDOWS_OS = os.name == "nt"


class Fixture(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="runfob test ' ")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.out = self.root / "output"
        self.assets = self.root / "assets"
        self.assets.mkdir()
        for asset in ASSETS:
            data = (
                f"#!/bin/sh\n# {asset}\n"
                'printf "%s\\n" "$@" > "$TEST_LAUNCHED"\n'
                '[ "$#" = 1 ] && [ "$1" = setup ] && [ -t 0 ] || exit 47\n'
                'exit "$TEST_SETUP_STATUS"\n'
            ).encode()
            (self.assets / asset).write_bytes(data)
        self.home = self.root / "new home"
        self.home.mkdir(mode=0o700)
        self.requests = self.root / "requested"
        self.launched = self.root / "launched"
        self.env = {
            "HOME": str(self.home),
            "TEST_ASSETS": str(self.assets),
            "TEST_LAUNCHED": str(self.launched),
            "TEST_SETUP_STATUS": "0",
            "TEST_REQUESTS": str(self.requests),
            "TEST_RELEASE": RELEASE,
        }
        generate(VERSION, self.assets, self.out)


class Generator(Fixture):
    def test_command_line_generates_the_same_bytes_and_only_the_expected_files(self):
        output = self.root / "another output"
        subprocess.run(
            [sys.executable, str(HERE / "generate.py"), "--version", VERSION,
             "--assets", str(self.assets), "--out", str(output)],
            check=True,
        )
        self.assertEqual({p.name for p in output.iterdir()}, {"get", "ps"})
        for name in ("get", "ps"):
            body = (output / name).read_bytes()
            self.assertEqual(body, (self.out / name).read_bytes())
            self.assertNotIn(b"\r", body)
            self.assertNotIn(b"@@", body)
            self.assertIn(b"0.1.0", body)
            self.assertIn(b"sandwichfarm/runfob", body)
            for asset in ASSETS:
                pin = hashlib.sha256((self.assets / asset).read_bytes()).hexdigest().encode()
                self.assertEqual(body.count(pin), int((name == "ps") == (asset == WINDOWS)))
        # pwsh - executes a multi-line block only after an extra empty line.
        self.assertTrue((output / "ps").read_bytes().endswith(b"}\n\n"))

    def test_cli_failure_has_an_actionable_error(self):
        import contextlib
        import io

        error = io.StringIO()
        argv = ["generate.py", "--version", "v1.0", "--assets", str(self.assets),
                "--out", str(self.out)]
        with patch.object(sys, "argv", argv), contextlib.redirect_stderr(error):
            with self.assertRaises(SystemExit) as result:
                builder.main()
        self.assertEqual(result.exception.code, 2)
        self.assertIn("without the v prefix", error.getvalue())

    def test_malformed_template_cannot_publish(self):
        (self.root / "get.sh.in").write_text("unfilled @@PLACEHOLDER@@")
        with patch.object(builder, "TEMPLATES", self.root):
            with self.assertRaisesRegex(ValueError, "Unresolved release data"):
                generate("1.2.3", self.assets, self.out)
        self.assertIn(VERSION, (self.out / "get").read_text())

    def test_release_candidates_and_unsafe_versions(self):
        generate("1.2.3-rc.2", self.assets, self.out)
        for version in ("", "1.0", "v1.2.3", "0.2.0;echo bad", "1.0.0\n", "1.0.0-$(whoami)", "1.0.0/evil"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                generate(version, self.assets, self.out)
        for script in ("get", "ps"):
            self.assertIn("1.2.3-rc.2", (self.out / script).read_text())

    def test_missing_empty_or_nonregular_asset_cannot_publish_half_a_release(self):
        path = self.assets / WINDOWS
        path.unlink()
        for mode in ("missing", "empty", "directory"):
            with self.subTest(mode=mode):
                if mode == "empty":
                    path.touch()
                if mode == "directory":
                    path.unlink()
                    path.mkdir()
                with self.assertRaises(ValueError):
                    generate("1.2.3", self.assets, self.out)
                for script in ("get", "ps"):
                    self.assertIn(VERSION, (self.out / script).read_text())

    @unittest.skipIf(WINDOWS_OS, "Windows reparse points have their own native test")
    def test_generator_refuses_linked_asset_or_output(self):
        alias = self.root / "linked"
        alias.symlink_to(self.assets, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "real directories"):
            generate(VERSION, alias, self.out)
        old = self.assets / WINDOWS
        target = self.root / "elsewhere"
        old.rename(target)
        old.symlink_to(target)
        with self.assertRaises(ValueError):
            generate(VERSION, self.assets, self.out)
        old.unlink()
        target.rename(old)
        (self.out / "get").unlink()
        (self.out / "get").symlink_to(self.root / "unrelated")
        with self.assertRaises(ValueError):
            generate(VERSION, self.assets, self.out)
        self.assertFalse((self.root / "unrelated").exists())


# Use a closed PATH. No curl, wget or gh from the host can make a real request.
TRANSPORT = """
import os
from pathlib import Path
import sys

transport = sys.argv[1]
args = sys.argv[2:]
root = Path(os.environ["TEST_ASSETS"])
source = root / os.environ["TEST_ASSET"]
url = os.environ["TEST_RELEASE"] + source.name
Path(os.environ["TEST_REQUESTS"]).write_text(transport + " " + source.name)
if transport == "curl":
    assert args[:2] == ["-q", "-fsSL"]
    assert args[args.index("--proto")+1] == "=https"
    assert args[args.index("--proto-redir")+1] == "=https"
    assert args[-1] == url
    dest = Path(args[args.index("--output")+1])
elif transport == "wget":
    assert {"--no-config","--https-only","--no-hsts"} <= set(args)
    assert args[-1] == url
    dest = Path(args[args.index("--output-document")+1])
else:
    assert transport == "gh"
    assert os.environ["GH_PROMPT_DISABLED"] == "1"
    assert args[:-1] == ["release","download","v0.1.0","--repo","github.com/sandwichfarm/runfob","--pattern",source.name,"--output"]
    dest = Path(args[-1])
assert (dest.parent.stat().st_mode & 0o077) == 0
assert dest.parent.parent == Path(os.environ["HOME"]) / ".local/bin"
assert not dest.exists()
failure = os.environ.get("TEST_FAILURE")
if failure == "link":
    dest.symlink_to(source)
elif failure == "swap":
    dest.write_bytes(source.read_bytes())
    (dest.parent.parent / "runfob").symlink_to(source)
elif failure == "empty":
    dest.touch()
elif failure == "corruption":
    dest.write_bytes(source.read_bytes() + b"bad")
elif failure == "interrupted":
    dest.write_bytes(b"partial")
    sys.exit(28)
else:
    dest.write_bytes(source.read_bytes())
"""


@unittest.skipIf(WINDOWS_OS, "POSIX installer")
class PosixInstaller(Fixture):
    def setUp(self):
        super().setUp()
        self.dest = self.home / ".local/bin/runfob"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.script = (self.out / "get").read_bytes()
        self.transport = self.root / "transport.py"
        self.transport.write_text(TRANSPORT)
        self.env.update(
            PATH=str(self.bin),
            TEST_TRANSPORT=str(self.transport),
            TEST_PYTHON=sys.executable,
            TEST_ASSET=ASSETS[0],
            TEST_OS="Darwin",
            TEST_ARCH="x86_64",
        )
        for name in ("id", "mkdir", "mktemp", "chmod", "mv", "rm", "rmdir", "stat"):
            self.link(name)
        self.link("sha256sum" if shutil.which("sha256sum") else "shasum")
        self.command("uname", 'case "$1" in -s) echo "$TEST_OS";; -m) echo "$TEST_ARCH";; esac')
        self.downloader("curl")

    def link(self, name):
        self.assertIsNotNone(shutil.which(name), name)
        (self.bin / name).symlink_to(shutil.which(name))

    def command(self, name, body):
        path = self.bin / name
        if path.is_symlink():
            path.unlink()
        path.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
        path.chmod(0o700)

    def downloader(self, name):
        self.command(name, f'exec "$TEST_PYTHON" "$TEST_TRANSPORT" {name} "$@"')

    def check_run(self, error=None, *, script=None, shell="/bin/sh"):
        proc = subprocess.run(
            [shell], env=self.env, cwd=self.root, timeout=15, capture_output=True,
            input=self.script if script is None else script,
        )
        log = (proc.stdout + proc.stderr).decode(errors="replace")
        if error is None:
            self.assertEqual(proc.returncode, 0, log)
            self.assertIn("runfob 0.1.0 verified", log)
            self.assertIn('"$HOME/.local/bin/runfob" setup', log)
        else:
            self.assertNotEqual(proc.returncode, 0, log)
            self.assertIn(error, proc.stderr.decode(errors="replace"), log)
        self.assertFalse(self.launched.exists(), "Redirected output must not run setup")
        self.assertEqual(list(self.dest.parent.glob(".runfob.*")), [])
        return log

    def previous(self):
        (self.home / ".local").mkdir(mode=0o700)
        self.dest.parent.mkdir(mode=0o700)
        self.dest.write_bytes(b"working previous release")
        self.dest.chmod(0o700)

    def test_mac_and_linux_native_assets(self):
        for osname, arch, asset in (
            ("Darwin", "x86_64", ASSETS[0]), ("Darwin", "arm64", ASSETS[1]),
            ("Linux", "x86_64", ASSETS[2]), ("Linux", "aarch64", ASSETS[3]),
            ("Linux", "arm64", ASSETS[3]),
        ):
            with self.subTest(os=osname, arch=arch):
                self.env.update(TEST_OS=osname, TEST_ARCH=arch, TEST_ASSET=asset)
                log = self.check_run()
                self.assertIn("export PATH=", log)
                self.assertEqual(self.dest.read_bytes(), (self.assets / asset).read_bytes())
                self.assertEqual(stat.S_IMODE(self.dest.stat().st_mode), 0o700)

    def test_native_uname_and_idempotent_install(self):
        (self.bin / "uname").unlink()
        self.link("uname")
        target = ("apple-darwin" if platform.system() == "Darwin" else "unknown-linux-musl")
        cpu = "aarch64" if platform.machine() in ("aarch64", "arm64") else "x86_64"
        self.env["TEST_ASSET"] = f"runfob-{cpu}-{target}"
        self.check_run()
        inode = self.dest.stat().st_ino
        self.requests.unlink()
        self.env["TEST_FAILURE"] = "interrupted"
        self.env["PATH"] += os.pathsep + str(self.dest.parent)
        self.assertNotIn("export PATH=", self.check_run())
        self.assertFalse(self.requests.exists())
        self.assertEqual(inode, self.dest.stat().st_ino)

    def test_wget_and_authenticated_gh(self):
        (self.bin / "curl").unlink()
        self.downloader("wget")
        self.check_run()
        self.assertEqual(self.requests.read_text(), "wget " + ASSETS[0])
        self.dest.unlink()
        self.env["RUNFOB_USE_GH"] = "1"
        self.check_run("requires GitHub CLI")
        self.downloader("gh")
        self.check_run()
        self.assertEqual(self.requests.read_text(), "gh " + ASSETS[0])

    def test_sha256_fallback(self):
        primary = self.bin / "sha256sum"
        if primary.exists():
            primary.unlink()
        if not (self.bin / "shasum").exists():
            if shutil.which("shasum"):
                self.link("shasum")
            else:
                self.command("shasum", """[ "$1 $2" = '-a 256' ]
exec "$TEST_PYTHON" -c 'import hashlib,sys; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest(), "-")'""")
        self.check_run()

    def test_no_digest_utility_or_failed_digest(self):
        for name in ("sha256sum", "shasum"):
            (self.bin / name).unlink(missing_ok=True)
        self.check_run("Install sha256sum or shasum")
        for name in ("shasum", "sha256sum"):
            pin = hashlib.sha256((self.assets / ASSETS[0]).read_bytes()).hexdigest()
            self.command(name, f"echo '{pin}  -'; exit 99")
            self.check_run(f"{name} could not verify")
        self.assertFalse(self.dest.exists())

    def test_unknown_platform_bad_home_and_missing_transport(self):
        self.env["TEST_ARCH"] = "i686"
        self.check_run("Unsupported machine")
        self.env["TEST_ARCH"] = "x86_64"
        for home in ("", "/", "relative", "/tmp/../other", str(self.root / "missing")):
            self.env["HOME"] = home
            self.check_run("home" if home.startswith("/") else "HOME")
        self.env["HOME"] = str(self.home)
        (self.bin / "curl").unlink()
        self.check_run("curl or GNU wget")
        self.assertFalse(self.dest.exists())
        self.assertFalse(self.requests.exists())

    def test_failed_upgrade_preserves_previous(self):
        self.previous()
        ino = self.dest.stat().st_ino
        for failure, reason in (
            ("corruption", "SHA-256 mismatch"), ("interrupted", "Could not download"),
            ("empty", "missing or empty"), ("link", "Refusing symbolic link"),
        ):
            with self.subTest(failure=failure):
                self.env["TEST_FAILURE"] = failure
                self.check_run(reason)
                self.assertEqual(self.dest.stat().st_ino, ino)
        del self.env["TEST_FAILURE"]
        self.command("mv", "exit 1")
        self.check_run("Could not replace the previous binary")
        self.assertEqual(self.dest.read_bytes(), b"working previous release")

    def test_link_checks_cover_home_parents_target_and_dangling_links(self):
        elsewhere = self.root / "other"
        elsewhere.mkdir()
        linked = self.root / "linked"
        linked.symlink_to(self.home)
        self.env["HOME"] = str(linked)
        self.check_run("Refusing symbolic link")
        self.env["HOME"] = str(self.home)
        for parent in (self.home / ".local", self.dest.parent):
            parent.symlink_to(elsewhere)
            self.check_run("Refusing symbolic link")
            parent.unlink()
            parent.mkdir(mode=0o700)
        self.assertFalse(list(elsewhere.iterdir()))
        file = elsewhere / "target"
        self.dest.symlink_to(file)
        self.check_run("Refusing symbolic link")
        file.write_text("unchanged")
        self.check_run("Refusing symbolic link")
        self.assertEqual(file.read_text(), "unchanged")
        self.assertFalse(self.requests.exists())

    def test_target_substituted_during_the_download(self):
        self.env["TEST_FAILURE"] = "swap"
        before = (self.assets / ASSETS[0]).read_bytes()
        self.check_run("Refusing symbolic link")
        self.assertTrue(self.dest.is_symlink())
        self.assertEqual(self.dest.read_bytes(), before)

    def test_wrong_owner_or_mutable_or_nonregular_destination(self):
        self.previous()
        self.dest.chmod(0o766)
        self.check_run("group or world writable")
        self.dest.unlink()
        self.dest.mkdir()
        self.check_run("Expected a regular file")
        self.command("stat", "echo 'not-the-user 700'")
        self.check_run("do not own")
        self.assertFalse(self.requests.exists())

    def test_truncated_script_writes_nothing(self):
        self.check_run("", script=self.script.rstrip()[:-1])
        self.assertFalse(self.dest.exists())
        self.assertFalse(self.requests.exists())

    def test_interactive_pipe_reopens_tty_and_propagates_setup_status(self):
        import fcntl
        import pty
        import termios

        import select
        import time

        def controlling_terminal():
            os.setsid()
            fcntl.ioctl(1, termios.TIOCSCTTY, 0)

        self.env["TEST_SETUP_STATUS"] = "37"
        master, slave = pty.openpty()
        try:
            proc = subprocess.Popen(
                ["/bin/sh"], stdin=subprocess.PIPE, stdout=slave, stderr=slave,
                env=self.env, preexec_fn=controlling_terminal, cwd=self.root,
            )
            log = bytearray()
            try:
                proc.stdin.write(self.script)
                proc.stdin.close()
                deadline = time.monotonic() + 15
                # Darwin can delay terminal teardown until its output is read.
                while proc.poll() is None and time.monotonic() < deadline:
                    if select.select([master], [], [], 0.1)[0]:
                        log.extend(os.read(master, 2048))
                self.assertEqual(proc.poll(), 37, log.decode(errors="replace"))
                self.assertEqual(self.launched.read_text(), "setup\n")
                self.assertEqual(list(self.dest.parent.glob(".runfob.*")), [])
            finally:
                if proc.poll() is None:
                    proc.kill()
        finally:
            os.close(slave)
            os.close(master)
        proc.wait(timeout=5)


@unittest.skipUnless(WINDOWS_OS or POWERSHELL, "requires pwsh (native Windows CI uses PowerShell 7)")
class PowerShellInstaller(Fixture):
    def setUp(self):
        super().setUp()
        self.assertIsNotNone(POWERSHELL, "PowerShell 7 must be on PATH")
        self.script = (self.out / "ps").read_text()
        self.dest = self.home / "runfob/runfob.exe"
        self.env.update(
            LOCALAPPDATA=str(self.home),
            USERPROFILE=str(self.home),
            POWERSHELL_TELEMETRY_OPTOUT="1",
            POWERSHELL_UPDATECHECK="Off",
            TEST_ASSET=WINDOWS,
        )

    def run_ps(self, *, prefix="", expect=0):
        # Even with an accidental platform mismatch, never fall back to a
        # real GitHub request. The transport fixture runs inside pwsh -.
        fixture = r'''
function Invoke-WebRequest([string] $Uri, [string] $OutFile, [int] $TimeoutSec, [int] $MaximumRedirection) {
    if ($Uri -cne ($env:TEST_RELEASE + $env:TEST_ASSET)) { throw "unexpected URL" }
    if ($TimeoutSec -ne 300 -or $MaximumRedirection -ne 5) { throw "missing download bounds" }
    [IO.File]::WriteAllText($env:TEST_REQUESTS, $Uri)
    if ($env:TEST_FAILURE -eq "interrupted") { throw "download interrupted" }
    if ($env:TEST_FAILURE -eq "corruption") { [IO.File]::WriteAllText($OutFile, "bad"); return }
    [IO.File]::Copy((Join-Path $env:TEST_ASSETS $env:TEST_ASSET), $OutFile)
}

'''
        env = dict(os.environ)
        for key in ("RUNFOB_USE_GH", "GH_TOKEN", "GITHUB_TOKEN", "TEST_FAILURE"):
            env.pop(key, None)
        env.update(self.env)
        proc = subprocess.run(
            [POWERSHELL, "-NoLogo", "-NoProfile", "-"],
            input=fixture + prefix + self.script, cwd=self.root, env=env,
            text=True, capture_output=True, timeout=30,
        )
        self.assertEqual(proc.returncode, expect, proc.stderr + proc.stdout[-800:])
        self.assertFalse(self.launched.exists())
        self.assertEqual(list(self.dest.parent.glob(".install-*")), [])
        return proc

    @unittest.skipIf(WINDOWS_OS, "requires a non-Windows machine")
    def test_piped_script_rejects_non_windows(self):
        proc = self.run_ps(expect=1)
        self.assertIn("requires Windows x64", proc.stderr)
        self.assertFalse(self.requests.exists())
        self.assertFalse(self.dest.exists())

    @unittest.skipUnless(WINDOWS_OS, "requires native Windows filesystem and access controls")
    def test_verified_upgrade_then_idempotent_install(self):
        proc = self.run_ps()
        self.assertIn(f"runfob {VERSION} verified at {self.dest}", proc.stdout)
        self.assertIn('\nStart setup: & "$env:LOCALAPPDATA\\runfob\\runfob.exe" setup', proc.stdout)
        self.assertEqual(self.requests.read_text(), RELEASE + WINDOWS)
        self.assertEqual(self.dest.read_bytes(), (self.assets / WINDOWS).read_bytes())
        self.requests.unlink()
        self.env["TEST_FAILURE"] = "interrupted"
        self.run_ps()
        self.assertFalse(self.requests.exists())
        self.dest.write_bytes(b"previous")
        self.assertIn("download interrupted", self.run_ps(expect=1).stderr)
        self.env["TEST_FAILURE"] = "corruption"
        self.assertIn("SHA-256 mismatch", self.run_ps(expect=1).stderr)
        self.assertEqual(self.dest.read_bytes(), b"previous")
        del self.env["TEST_FAILURE"]
        self.run_ps()
        self.assertEqual(self.dest.read_bytes(), (self.assets / WINDOWS).read_bytes())

    @unittest.skipUnless(WINDOWS_OS, "requires Windows junctions")
    def test_refuses_app_directory_junction(self):
        elsewhere = self.root / "other"
        elsewhere.mkdir()
        self.env["TEST_ELSEWHERE"] = str(elsewhere)
        prefix = (
            'New-Item -ItemType Junction -Path (Join-Path $env:LOCALAPPDATA "runfob") '
            '-Target $env:TEST_ELSEWHERE | Out-Null\n'
        )
        try:
            self.assertIn("reparse point", self.run_ps(prefix=prefix, expect=1).stderr)
            self.assertFalse(self.requests.exists())
            self.assertFalse(list(elsewhere.iterdir()))
        finally:
            if self.dest.parent.is_dir():
                self.dest.parent.rmdir()

    @unittest.skipUnless(WINDOWS_OS, "requires Windows command execution")
    def test_explicit_gh_transport_only(self):
        self.env["RUNFOB_USE_GH"] = "1"
        self.env["PATH"] = str(self.root) + os.pathsep + os.path.join(os.environ["SystemRoot"], "System32")
        (self.root / "gh.cmd").write_text(
            '@echo off\n'
            'if not "%GH_PROMPT_DISABLED%"=="1" exit /b 5\n'
            'if not "%1 %2 %3"=="release download v0.1.0" exit /b 6\n'
            'if not "%4 %5"=="--repo github.com/sandwichfarm/runfob" exit /b 7\n'
            'if not "%6 %7 %8"=="--pattern %TEST_ASSET% --output" exit /b 8\n'
            'copy /b "%TEST_ASSETS%\\%~7" "%~9" >nul\n'
            'exit /b %errorlevel%\n'
        )
        self.run_ps()
        self.assertFalse(self.requests.exists())
        self.assertEqual(self.dest.read_bytes(), (self.assets / WINDOWS).read_bytes())


if __name__ == "__main__":
    unittest.main()
