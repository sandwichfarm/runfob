#!/usr/bin/env python3
"""Extract the two signed preview indexes from gh run view --log on stdin."""

import argparse
import base64
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


PUBLIC_KEY = Path(__file__).resolve().parents[1] / "signing" / "release.pub"
NAMES = ("release.json", "SHA256SUMS")


def receive(lines, directory):
    signatures = {}
    for line in lines:
        match = re.search(rb"(?:^|\s)runfob (release\.json|SHA256SUMS)\.sig ([a-zA-Z0-9+/]{86}==)$",
                          line.rstrip())
        if not match:
            continue
        name = match[1].decode("ascii")
        if name in signatures:
            raise ValueError(f"Duplicate signature for {name}")
        signatures[name] = base64.b64decode(match[2], validate=True)
    if set(signatures) != set(NAMES):
        raise ValueError("Expected both public signatures from the successful preview job")
    if directory.is_symlink() or not directory.is_dir():
        raise ValueError("Select the original asset directory")
    with tempfile.TemporaryDirectory(dir=directory) as work:
        for name in NAMES:
            source = directory / name
            target = directory / (name + ".sig")
            if not source.is_file() or source.is_symlink() or os.path.lexists(target):
                raise ValueError(f"Missing index or existing signature for {name}")
            signature = Path(work) / target.name
            signature.write_bytes(signatures[name])
            subprocess.run(
                ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", PUBLIC_KEY,
                 "-in", source, "-sigfile", signature],
                check=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            )
        for name in NAMES:
            filename = name + ".sig"
            os.link(Path(work) / filename, directory / filename)
    print("Both signatures verified against signing/release.pub.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", required=True, type=Path)
    try:
        receive(sys.stdin.buffer, parser.parse_args().assets)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
