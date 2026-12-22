#!/usr/bin/env python3
"""Verify an unsigned runfob draft and fetch only its two signing inputs.

The workflow supplies the SHA-256 of SHA256SUMS from the trusted build job.
GitHub requires push access to list drafts. This step performs only GETs.
"""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import threading
from typing import NamedTuple


HERE = Path(__file__).resolve().parent


def load(path):
    # Python -I excludes the working directory. Load only checkout-owned files.
    spec = importlib.util.spec_from_file_location(path.stem, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gh = load(HERE / "publish.py")
manifest = load(HERE / "manifest.py")
installer = load(HERE.parent / "install" / "generate.py")
INDEX, SUMS = manifest.INDEX, manifest.SUMS
REQUIRED = {
    INDEX, SUMS, "get", "ps", "efi.img", "runfob-crates.tar.gz",
    *installer.ASSETS, *manifest.SIDECARS,
    *(name + ".squashfs" for name in manifest.IDS if name != "efi"),
}


class Asset(NamedTuple):
    id: int
    size: int
    digest: str


def check_repository():
    raw = gh.run((*gh.API, f"repos/{gh.REPO}"), "Checking the release repository")
    try:
        repo = json.loads(raw)
    except (ValueError, RecursionError):
        raise gh.PublishError("Invalid repository response") from None
    if (not isinstance(repo, dict) or repo.get("full_name") != "sandwichfarm/runfob"
            or repo.get("private") is not True):
        raise gh.PublishError("Expected the private sandwichfarm/runfob repository")


def draft(tag, commit, release_id=None):
    gh.check_tag(tag, commit)
    row = gh.find_release(tag)
    if row is None:
        raise gh.PublishError("Draft unavailable. Listing drafts requires push access")
    return gh.check_release(row, tag, commit, release_id)


def inventory(release_id, digest):
    records = gh.rows(gh.api(f"releases/{release_id}/assets?per_page=100", pages=True))
    assets = {}
    ids = set()
    names = set()
    for row in records:
        name, size, server_digest = row.get("name"), row.get("size"), row.get("digest")
        asset_id = gh.number(row.get("id"))
        if (not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9+_.-]{0,254}", name)
                or name.lower().endswith(".sig") or name.lower() in names or asset_id in ids):
            raise gh.PublishError("Invalid, signed or duplicate draft asset")
        if (row.get("state") != "uploaded" or type(size) is not int or not 0 <= size < 2**31
                or not isinstance(server_digest, str) or not re.fullmatch("sha256:[0-9a-f]{64}", server_digest)):
            raise gh.PublishError(f"Invalid upload state, size or digest for {name}")
        assets[name] = Asset(asset_id, size, server_digest[7:])
        names.add(name.lower())
        ids.add(asset_id)

    missing = sorted(name for name in REQUIRED if name not in assets or not assets[name].size)
    if missing:
        raise gh.PublishError("Missing or empty draft assets: " + ", ".join(missing))
    archives = sorted(name for name in assets if name.startswith("runfob-sources-"))
    if not archives or any(name != f"runfob-sources-{i:03d}.tar" or not assets[name].size
                           for i, name in enumerate(archives, 1)):
        raise gh.PublishError("Expected complete numbered runfob source archives")
    if assets[INDEX].size > 65536 or assets[SUMS].size > 1024 * 1024:
        raise gh.PublishError("Draft signing metadata exceeds its size limit")

    # Reconstruct the canonical, sorted list from every server record. Its
    # trusted digest covers the exact names and hashes, including release.json.
    sums = "".join(f"{assets[name].digest}  {name}\n" for name in sorted(assets) if name != SUMS).encode("ascii")
    if (assets[SUMS].digest != digest or assets[SUMS].size != len(sums)
            or hashlib.sha256(sums).hexdigest() != digest):
        raise gh.PublishError("Draft inventory differs from the trusted build digest")
    return assets, sums


def download(name, asset):
    # Use the verified numeric ID, never a URL from a metadata record.
    cmd = (*gh.API, gh.endpoint(f"releases/assets/{asset.id}"), "-H", "Accept: application/octet-stream")
    with subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, env=gh.environment(True)) as child:
        timer = threading.Timer(120, child.kill)
        timer.start()
        try:
            data = child.stdout.read(asset.size + 1)
            if len(data) != asset.size or hashlib.sha256(data).hexdigest() != asset.digest:
                raise gh.PublishError(f"Incorrect bytes downloaded for {name}")
            if child.wait():
                raise gh.PublishError(f"Failed to download {name}")
        finally:
            timer.cancel()
            timer.join()
            if child.poll() is None:
                child.kill()
    return data


def verify_manifest(raw, version, assets):
    try:
        document = json.loads(raw.decode("ascii"), object_pairs_hook=manifest.unique_fields)
    except (ValueError, RecursionError):
        raise gh.PublishError("Invalid release JSON") from None
    if (not isinstance(document, dict) or set(document) != {"schema", "version", "components"}
            or type(document["schema"]) is not int or document["schema"] != 1
            or document["version"] != version or not isinstance(document["components"], list)
            or len(document["components"]) != len(manifest.IDS)):
        raise gh.PublishError("Unexpected release schema, version or component set")
    hashes = {name: asset.digest for name, asset in assets.items()}
    for name, item in zip(manifest.IDS, document["components"]):
        # Share the builder's exact filename, type, length, label and hash checks.
        manifest.component(name, json.dumps(item).encode("ascii"), assets, hashes)
    canonical = json.dumps(document, sort_keys=True, separators=(",", ":")) + "\n"
    if canonical.encode("ascii") != raw:
        raise gh.PublishError("Expected canonical release.json bytes")


def save(directory, documents):
    directory.mkdir(mode=0o700)
    created = []
    try:
        for name, data in documents.items():
            path = directory / name
            with os.fdopen(os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb") as stream:
                created.append(path)
                stream.write(data)
    except BaseException:
        for path in created:
            path.unlink(missing_ok=True)
        directory.rmdir()
        raise


def verify(version, commit, digest, out):
    if (not manifest.VERSION.fullmatch(version) or len(version) > 128
            or not re.fullmatch("[0-9a-fA-F]{40}", commit) or not re.fullmatch("[0-9a-f]{64}", digest)):
        raise gh.PublishError("Expected a release version, full commit SHA and lowercase SHA-256 digest")
    if os.path.lexists(out):
        raise gh.PublishError("Choose a new signing input directory")
    if not os.environ.get("GH_TOKEN"):
        raise gh.PublishError("GH_TOKEN is required to read the private draft")
    tag, commit = "v" + version, commit.lower()
    check_repository()
    remote = gh.api(f"git/commits/{commit}")
    if not isinstance(remote, dict) or remote.get("sha") != commit:
        raise gh.PublishError("Unexpected release commit")
    release_id = draft(tag, commit)
    assets, expected_sums = inventory(release_id, digest)
    sums = download(SUMS, assets[SUMS])
    if sums != expected_sums:
        raise gh.PublishError("Downloaded SHA256SUMS differs from the draft inventory")
    index = download(INDEX, assets[INDEX])
    verify_manifest(index, version, assets)

    expected = {name: gh.Asset(record.size, record.digest) for name, record in assets.items()}
    current = gh.inventory(release_id, expected, complete=True)
    if current != {name: record.id for name, record in assets.items()}:
        raise gh.PublishError("GitHub assets were replaced during verification")
    draft(tag, commit, release_id)
    check_repository()
    save(out, {INDEX: index, SUMS: sums})
    print(f"Verified {gh.REPO} draft {tag} at {commit} with {len(assets)} assets")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--digest", required=True, help="trusted build SHA-256 of SHA256SUMS")
    parser.add_argument("--out", type=Path, required=True, help="new directory for signing inputs")
    args = parser.parse_args(argv)
    try:
        verify(args.version, args.commit, args.digest, args.out)
    except (OSError, ValueError, gh.PublishError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
