#!/usr/bin/env python3
"""Build or verify runfob release.json and SHA256SUMS from a flat asset directory.

The signer handles detached signatures separately. This tool never reads them.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import tempfile
from typing import NamedTuple


IDS = ("efi", "host", "worker", "node", "python", "rust", "native")
SIDECARS = {name + ".json" for name in IDS}
FIELDS = {"id", "version", "filename", "bytes", "sha256", "label"}
INDEX = "release.json"
SUMS = "SHA256SUMS"
VERSION = re.compile(
    r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*)?"
)


class Identity(NamedTuple):
    device: int
    inode: int
    size: int
    mtime_ns: int
    ctime_ns: int


def identity(info):
    return Identity(info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def inventory(directory):
    """Reject links, nested directories and ambiguous checksum filenames."""
    if not stat.S_ISDIR(directory.lstat().st_mode):
        raise ValueError("Expected a real release asset directory")
    files = {}
    seen = {name.lower(): name for name in (INDEX, SUMS)}
    for path in directory.iterdir():
        name = path.name
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode):
            raise ValueError(f"Expected a regular release file at {path}")
        if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9+_.-]*", name):
            raise ValueError(f"Unsafe release filename {name!r}")
        if seen.setdefault(name.lower(), name) != name:
            raise ValueError(f"Ambiguous release filename {name!r}")
        if info.st_size >= 2**31:
            raise ValueError(f"{name} must be smaller than 2 GiB")
        files[name] = identity(info)
    return files


def read_asset(path, expected, capture=False):
    """Stream each image once. Capture only bounded metadata in memory."""
    digest = hashlib.sha256()
    body = bytearray()
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    with os.fdopen(os.open(path, flags), "rb") as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or identity(info) != expected:
            raise ValueError(f"{path.name} changed before hashing")
        total = 0
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            total += len(chunk)
            if total > info.st_size:
                raise ValueError(f"{path.name} grew while hashing")
            digest.update(chunk)
            if capture:
                body.extend(chunk)
        if total != info.st_size or identity(os.fstat(stream.fileno())) != expected:
            raise ValueError(f"{path.name} changed while hashing")
    return digest.hexdigest(), body


def unique_fields(pairs):
    record = dict(pairs)
    if len(record) != len(pairs):
        raise ValueError("Duplicate JSON field")
    return record


def component(name, body, files, hashes):
    try:
        item = json.loads(body.decode("utf-8"), object_pairs_hook=unique_fields)
    except (ValueError, RecursionError) as error:
        raise ValueError(f"Invalid {name}.json: {error}") from error
    if not isinstance(item, dict) or set(item) != FIELDS:
        raise ValueError(f"Wrong fields in {name}.json")
    filename = "efi.img" if name == "efi" else name + ".squashfs"
    if item["id"] != name or item["filename"] != filename:
        raise ValueError(f"Unexpected component or filename in {name}.json")
    if not isinstance(item["version"], str) or not re.fullmatch(r"[!-~]{1,128}", item["version"]):
        raise ValueError(f"Invalid component version in {name}.json")
    if not isinstance(item["label"], str) or not re.fullmatch(r"[A-Za-z0-9+_.-]{0,100}", item["label"]):
        raise ValueError(f"Invalid component label in {name}.json")
    if filename not in hashes:
        raise ValueError(f"Missing {filename}")
    size = files[filename].size
    if type(item["bytes"]) is not int or size == 0 or item["bytes"] != size:
        raise ValueError(f"Incorrect size for {filename}")
    if item["sha256"] != hashes[filename]:
        raise ValueError(f"Incorrect SHA-256 for {filename}")
    return item


def require_exact(directory, files, name, expected):
    if name not in files:
        raise ValueError(f"Missing {name}")
    if files[name].size != len(expected) or read_asset(directory / name, files[name], True)[1] != expected:
        raise ValueError(f"{name} does not match the release assets")


def build(version, assets, *, checksums_only=False, verify=False):
    if not VERSION.fullmatch(version) or len(version) > 128:
        raise ValueError("Use a release version such as 0.1.0 without a v prefix")
    files = inventory(assets)
    missing = SIDECARS.difference(files)
    if missing:
        raise ValueError(f"Missing component metadata: {', '.join(sorted(missing))}")

    hashes = {}
    metadata = {}
    for name, info in files.items():
        if name in (INDEX, SUMS) or name.endswith(".sig"):
            continue
        sidecar = name in SIDECARS
        if sidecar and info.size > 65536:
            raise ValueError(f"{name} exceeds 64 KiB")
        hashes[name], body = read_asset(assets / name, info, sidecar)
        if sidecar:
            metadata[name] = body

    entries = [component(name, metadata[name + ".json"], files, hashes) for name in IDS]
    document = {"schema": 1, "version": version, "components": entries}
    encoded = json.dumps(document, sort_keys=True, separators=(",", ":")) + "\n"
    index = encoded.encode("ascii")
    hashes[INDEX] = hashlib.sha256(index).hexdigest()
    sums = "".join(f"{hashes[name]}  {name}\n" for name in sorted(hashes)).encode("ascii")

    # Reconstruct the exact expected bytes instead of following paths supplied
    # in an existing checksum file. This catches omissions and extra assets too.
    if verify or checksums_only:
        require_exact(assets, files, INDEX, index)
    if verify:
        require_exact(assets, files, SUMS, sums)
    if inventory(assets) != files:
        raise ValueError("The release asset directory changed while hashing")
    if verify:
        return

    outputs = {SUMS: sums} if checksums_only else {INDEX: index, SUMS: sums}
    with tempfile.TemporaryDirectory(prefix=".manifest-", dir=assets) as temp:
        for name, data in outputs.items():
            path = Path(temp) / name
            path.write_bytes(data)
            path.chmod(0o644)
        for name in outputs:
            os.replace(Path(temp) / name, assets / name)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="release version, e.g. 0.1.0")
    parser.add_argument("--assets", required=True, type=Path, help="flat release asset directory")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--checksums-only", action="store_true", help="validate release.json and refresh SHA256SUMS")
    mode.add_argument("--verify", action="store_true", help="check the manifest and exact file list without writing")
    args = parser.parse_args(argv)
    try:
        build(args.version, args.assets, checksums_only=args.checksums_only, verify=args.verify)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
