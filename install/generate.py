#!/usr/bin/env python3
"""Render the two public bootstrap scripts from the exact release binaries."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import tempfile


TEMPLATES = Path(__file__).resolve().parent
ASSETS = (
    "runfob-x86_64-apple-darwin",
    "runfob-aarch64-apple-darwin",
    "runfob-x86_64-unknown-linux-musl",
    "runfob-aarch64-unknown-linux-musl",
    "runfob-x86_64-pc-windows-msvc.exe",
)
# These strings go into shell syntax and a GitHub tag. No shell metacharacters.
VERSION = re.compile(
    r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?"
)


def digest(asset: Path) -> str:
    if asset.is_symlink() or not asset.is_file() or asset.stat().st_size == 0:
        raise ValueError(f"Expected a nonempty regular binary at {asset}")
    sha = hashlib.sha256()
    with asset.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(chunk)
    return sha.hexdigest()


def generate(version: str, assets: Path, out: Path) -> None:
    if not VERSION.fullmatch(version):
        raise ValueError("Use a version such as 0.1.0 or 0.1.0-rc.1 without the v prefix")
    if assets.is_symlink() or out.is_symlink():
        raise ValueError("Use real directories for the assets and output")
    pins = {name: digest(assets / name) for name in ASSETS}
    scripts = {}
    for filename, template in (("get", "get.sh.in"), ("ps", "ps.ps1.in")):
        dest = out / filename
        if dest.is_symlink() or (dest.exists() and not dest.is_file()):
            raise ValueError(f"Refusing to overwrite {dest}")
        script = (TEMPLATES / template).read_text(encoding="ascii")
        script = script.replace("@@VERSION@@", version)
        for name, pin in pins.items():
            script = script.replace(f"@@{name}@@", pin)
        if "@@" in script:
            raise ValueError(f"Unresolved release data in {template}")
        # pwsh - reads statements as an interactive host. A blank line submits
        # the closing brace. Do not rely on an editor preserving trailing lines.
        ending = "\n\n" if filename == "ps" else "\n"
        scripts[dest] = (script.rstrip("\n") + ending).encode("ascii")

    # Check every input before publishing either file. Use LF even on Windows.
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".install-", dir=out) as directory:
        for dest, body in scripts.items():
            source = Path(directory) / dest.name
            source.write_bytes(body)
            source.chmod(0o755 if dest.name == "get" else 0o644)
            os.replace(source, dest)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="release version, e.g. 0.1.0")
    parser.add_argument("--assets", required=True, type=Path, help="directory with the five native CLIs")
    parser.add_argument("--out", required=True, type=Path, help="web root for /get and /ps")
    args = parser.parse_args()
    try:
        generate(args.version, args.assets, args.out)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
