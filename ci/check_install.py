#!/usr/bin/env python3
"""Verify the public installer, repeat it in a disposable home and check every USB plan."""
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
PUBLIC_KEY = ROOT / "signing/release.pub"
RELEASES = "https://github.com/sandwichfarm/runfob/releases/download"
SITE = "https://runfob.sandwich.farm"
PLANS = "api/v1/plans.json"


def native_asset(system, machine):
    arch = {"arm64": "aarch64", "amd64": "x86_64"}.get(machine.lower(), machine.lower())
    if system == "Windows" and arch == "x86_64":
        return "runfob-x86_64-pc-windows-gnu.exe"
    targets = {"Darwin": "apple-darwin", "Linux": "unknown-linux-musl"}
    if system in targets and arch in ("x86_64", "aarch64"):
        return f"runfob-{arch}-{targets[system]}"
    raise ValueError(f"No public installer for {system}/{machine}")


def workspace_version():
    with (ROOT / "Cargo.toml").open("rb") as source:
        version = tomllib.load(source).get("workspace", {}).get("package", {}).get("version")
    if not isinstance(version, str) or not re.fullmatch(
        r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?", version
    ):
        raise ValueError("Invalid workspace release version")
    return version


def isolated_environment(home):
    # Do not inherit credentials, gh mode, proxy settings or shell startup hooks.
    keep = ("PATH", "SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "ProgramFiles")
    env = {key: os.environ[key] for key in keep if key in os.environ}
    for subdir in ("AppData/Local", "AppData/Roaming", "tmp"):
        (home / subdir).mkdir(parents=True)
    env.update(
        HOME=str(home), USERPROFILE=str(home), LOCALAPPDATA=str(home / "AppData/Local"),
        APPDATA=str(home / "AppData/Roaming"), TMPDIR=str(home / "tmp"),
        TMP=str(home / "tmp"), TEMP=str(home / "tmp"), POWERSHELL_TELEMETRY_OPTOUT="1",
        POWERSHELL_UPDATECHECK="Off",
    )
    return env


def run(env, operation, command, *, payload=None, timeout=60):
    try:
        return subprocess.run(
            command, env=env, cwd=env["HOME"], capture_output=True, check=True,
            input=payload, stdin=subprocess.DEVNULL if payload is None else None, timeout=timeout,
        ).stdout
    except subprocess.CalledProcessError as error:
        detail = error.stderr.decode("utf-8", "replace").strip()[-1000:]
        raise RuntimeError(f"{operation} failed (exit {error.returncode}): {detail!r}") from error
    except subprocess.TimeoutExpired as error:
        raise RuntimeError(f"{operation} timed out after {timeout} seconds") from error


def download(env, url):
    curl = "curl.exe" if os.name == "nt" else "curl"
    data = run(env, f"Download {url}", [
        curl, "-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2",
        "--connect-timeout", "15", "--max-time", "60", "--max-filesize", "4194304",
        "--retry", "2", url,
    ], timeout=200)
    if not data:
        raise ValueError(f"Empty download from {url}")
    return data


def checksums(raw):
    hashes = {}
    seen = set()
    for line in raw.decode("ascii").splitlines():
        match = re.fullmatch(r"([0-9a-f]{64})  ([a-zA-Z0-9][a-zA-Z0-9+_.-]*)", line)
        if not match:
            raise ValueError("Malformed SHA256SUMS entry")
        digest, name = match.groups()
        if name.lower() in seen:
            raise ValueError(f"Duplicate SHA256SUMS entry for {name}")
        seen.add(name.lower())
        hashes[name] = digest
    return hashes


def verify_digest(hashes, name, data):
    if name not in hashes:
        raise ValueError(f"Missing SHA256SUMS entry for {name}")
    if hashlib.sha256(data).hexdigest() != hashes[name]:
        raise ValueError(f"SHA-256 mismatch for {name}")


def verified_release(env, release, version):
    release.mkdir()
    for name in ("release.json", "SHA256SUMS"):
        for filename in (name, name + ".sig"):
            (release / filename).write_bytes(download(env, f"{RELEASES}/v{version}/{filename}"))
        run(env, f"Verify {name} signature", [
            "openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", PUBLIC_KEY,
            "-in", release / name, "-sigfile", release / (name + ".sig"),
        ])
    hashes = checksums((release / "SHA256SUMS").read_bytes())
    raw = (release / "release.json").read_bytes()
    verify_digest(hashes, "release.json", raw)
    manifest = json.loads(raw)
    if not isinstance(manifest, dict) or manifest.get("schema") != 1 or manifest.get("version") != version:
        raise ValueError(f"Expected a schema 1 release.json for runfob {version}")
    return hashes


def install(env, version, asset, hashes):
    windows = asset.endswith(".exe")
    name = "ps" if windows else "get"
    shell = ["pwsh", "-NoLogo", "-NoProfile", "-NonInteractive", "-"] if windows else ["sh"]
    destination = (Path(env["LOCALAPPDATA"]) / "runfob/runfob.exe" if windows
                   else Path(env["HOME"]) / ".local/bin/runfob")
    script = download(env, f"{SITE}/{name}")
    verify_digest(hashes, name, script)
    if asset not in hashes:
        raise ValueError(f"Missing SHA256SUMS entry for {asset}")
    previous = None
    for mode in ("Fresh", "Repeat"):
        log = run(env, f"{mode} /{name} installation", shell, payload=script, timeout=960)
        if f"runfob {version} verified at ".encode() not in log:
            raise ValueError(f"{mode} /{name} installation did not report success")
        info = destination.lstat()
        if not stat.S_ISREG(info.st_mode) or destination.resolve() != destination:
            raise ValueError(f"Expected a regular installed executable at {destination}")
        verify_digest(hashes, asset, destination.read_bytes())
        result = run(env, f"{mode} installation version check", [destination, "--version"])
        if result.strip() != f"runfob {version}".encode():
            raise ValueError(f"Unexpected {mode.lower()} installation version: {result[:100]!r}")
        identity = info.st_dev, info.st_ino, info.st_mtime_ns
        if previous is not None and previous != identity:
            raise ValueError("Repeat installation rewrote an already verified executable")
        previous = identity
        print(f"{mode} /{name} installation verified for {asset} v{version}", flush=True)
    return destination


def check(out):
    version = workspace_version()
    asset = native_asset(platform.system(), platform.machine())
    out.mkdir(mode=0o700, parents=True, exist_ok=False)
    out = out.resolve()
    release = out / "release"
    public = out / "public"
    executable = out / ("cli.exe" if asset.endswith(".exe") else "cli")
    with tempfile.TemporaryDirectory(dir=out) as home:
        env = isolated_environment(Path(home))
        hashes = verified_release(env, release, version)
        installed = install(env, version, asset, hashes)
        shutil.copyfile(installed, executable)
        executable.chmod(0o700)
        verify_digest(hashes, asset, executable.read_bytes())
        plans = public / PLANS
        plans.parent.mkdir(parents=True)
        plans.write_bytes(download(env, f"{SITE}/{PLANS}"))
        report = run(env, "Compare all public USB plans", [
            sys.executable, "-I", ROOT / "ci/check_plans.py", public, release, executable,
        ], timeout=300)
        print(report.decode("utf-8").strip())


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: check_install.py NEW_OUTPUT_DIRECTORY")
    try:
        check(Path(sys.argv[1]))
    except (OSError, RuntimeError, ValueError) as error:
        sys.exit(f"Public installation check failed: {error}")
