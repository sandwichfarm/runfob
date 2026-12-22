#!/usr/bin/env python3
"""Stage runfob assets on GitHub and verify every download before publication.

The default leaves a signed draft. Use --unsigned for the initial unsigned
draft, then rerun with the same files plus both signatures. Only --publish
can publish a draft. The workflow serializes publishers for each release tag.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import threading
import time
from typing import NamedTuple


HERE = Path(__file__).resolve().parent
NOTES = HERE / "release-notes.md"
PUBLIC_KEY = HERE.parent / "signing" / "release.pub"
REPO = "sandwichfarm/runfob"
HOST = "github.com"
RELEASE = ("gh", "release")
REPO_ARG = ("--repo", f"{HOST}/{REPO}")
API = ("gh", "api", "--hostname", HOST, "-H", "X-GitHub-Api-Version: 2026-03-10")
SIGNATURES = {"release.json.sig", "SHA256SUMS.sig"}
TIMEOUT = 3600
ATTEMPTS = 3


class PublishError(Exception):
    """Sanitized failure suitable for a public CI log."""


class CommandError(PublishError):
    """A command failed and the remote outcome may be unknown."""


class Asset(NamedTuple):
    size: int
    digest: str


def environment(github):
    # Keep signing credentials, debug overrides and alternate hosts out of
    # subprocesses. Only gh receives the workflow's GitHub authentication.
    env = {"PATH": os.environ.get("PATH", os.defpath), "LC_ALL": "C"}
    if github:
        for key in ("HOME", "GH_TOKEN", "GITHUB_TOKEN"):
            if key in os.environ:
                env[key] = os.environ[key]
        env.update(GH_HOST=HOST, GH_REPO=REPO, GH_PROMPT_DISABLED="1",
                   GH_NO_UPDATE_NOTIFIER="1", NO_COLOR="1")
    return env


def run(command, description, *, cwd=None, timeout=120):
    try:
        return subprocess.run(
            command, cwd=cwd, env=environment(command[0] == "gh"),
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            check=True, timeout=timeout,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        raise CommandError(f"{description} failed") from None


def snapshot(directory):
    if not stat.S_ISDIR(directory.lstat().st_mode):
        raise PublishError("Expected a release asset directory")
    result = {}
    for path in directory.iterdir():
        info = path.lstat()
        if not stat.S_ISREG(info.st_mode):
            raise PublishError("Only regular release assets are permitted")
        result[path.name] = (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)
    return result


def local_assets(directory, version, unsigned):
    original = snapshot(directory)
    if any(info[2] == 0 for info in original.values()):
        raise PublishError("GitHub release assets must be nonempty")
    signatures = {name for name in original if name.lower().endswith(".sig")}
    if signatures != (set() if unsigned else SIGNATURES):
        raise PublishError("Unsigned drafts require no signatures. Signed releases require exactly both signatures")
    run((sys.executable, "-I", str(HERE / "manifest.py"), "--version", version,
         "--assets", str(directory), "--verify"), "Local release metadata verification", timeout=TIMEOUT)
    for name in sorted(signatures):
        if original[name][2] != 64:
            raise PublishError(f"Expected a 64-byte signature for {name}")
        run(("openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-inkey", str(PUBLIC_KEY),
             "-in", str(directory / name[:-4]), "-sigfile", str(directory / name)), f"Checking {name}")

    # manifest.py just hashed all payloads. Reuse its exact canonical digest
    # list and hash only the checksum list and signatures outside that list.
    expected = {}
    checksums = (directory / "SHA256SUMS").read_bytes()
    for line in checksums.decode("ascii").splitlines():
        digest, _, name = line.partition("  ")
        if name not in original or name in expected or not re.fullmatch("[0-9a-f]{64}", digest):
            raise PublishError("Invalid local checksum record")
        expected[name] = Asset(original[name][2], digest)
    for name in signatures | {"SHA256SUMS"}:
        data = checksums if name == "SHA256SUMS" else (directory / name).read_bytes()
        expected[name] = Asset(len(data), hashlib.sha256(data).hexdigest())
    if original.keys() != expected.keys() or snapshot(directory) != original:
        raise PublishError("The release assets changed during local verification")
    return original, expected


def endpoint(path):
    return f"repos/{REPO}/{path}"


def api(path, *flags, pages=False):
    command = [*API, endpoint(path), *flags]
    if pages:
        command.extend(("--paginate", "--slurp"))
    data = run(command, f"GitHub API request for {path}")
    try:
        result = json.loads(data)
    except (ValueError, RecursionError):
        raise PublishError("Invalid JSON response from GitHub") from None
    if pages:
        if not isinstance(result, list) or not result or not all(isinstance(p, list) for p in result):
            raise PublishError("Incomplete GitHub pagination response")
        result = [item for page in result for item in page]
    return result


def rows(data):
    if not isinstance(data, list) or not all(isinstance(item, dict) for item in data):
        raise PublishError("Unexpected GitHub list response")
    return data


def number(value):
    if type(value) is not int or value <= 0:
        raise PublishError("Invalid GitHub object ID")
    return value


def check_tag(tag, commit, *, required=False):
    # Matching refs returns [] for an absent tag. A failed request must never
    # be mistaken for permission to create a new tag.
    refs = rows(api(f"git/matching-refs/tags/{tag}"))
    if any(not isinstance(ref.get("ref"), str) for ref in refs):
        raise PublishError("Incomplete GitHub tag response")
    matches = [ref for ref in refs if ref.get("ref") == f"refs/tags/{tag}"]
    if not matches and not required:
        return
    if len(matches) != 1:
        raise PublishError(f"Missing or ambiguous Git tag {tag}")
    obj = matches[0].get("object")
    seen = set()
    while isinstance(obj, dict) and obj.get("type") == "tag":
        oid = obj.get("sha")
        if not isinstance(oid, str) or not re.fullmatch("[0-9a-f]{40}", oid) or oid in seen or len(seen) >= 8:
            raise PublishError("Invalid annotated Git tag")
        seen.add(oid)
        annotated = api(f"git/tags/{oid}")
        if not isinstance(annotated, dict) or annotated.get("sha") != oid:
            raise PublishError("Unexpected annotated tag response")
        obj = annotated.get("object")
    if not isinstance(obj, dict) or obj.get("type") != "commit" or obj.get("sha") != commit:
        raise PublishError(f"Git tag {tag} does not point to the tested commit")


def find_release(tag):
    # Published-by-tag lookup alone cannot discover a pending draft tag.
    releases = rows(api("releases?per_page=100", pages=True))
    if any(not isinstance(item.get("tag_name"), str) for item in releases):
        raise PublishError("Incomplete GitHub release response")
    matches = [item for item in releases if item.get("tag_name") == tag]
    if len(matches) > 1:
        raise PublishError(f"Multiple releases found for {tag}")
    return matches[0] if matches else None


def check_release(release, tag, commit, release_id=None, *, draft=True):
    if not isinstance(release, dict) or release.get("tag_name") != tag:
        raise PublishError(f"Expected a release for {tag}")
    if draft and release.get("draft") is False:
        raise PublishError(f"Refusing to modify published release {tag}")
    if release.get("draft") is not draft:
        raise PublishError(f"Expected {'a draft' if draft else 'publication'} for {tag}")
    if release.get("target_commitish") != commit:
        raise PublishError(f"{tag} does not target the tested commit")
    current = number(release.get("id"))
    if release_id is not None and current != release_id:
        raise PublishError("The GitHub release was replaced")
    return current


def open_draft(tag, commit):
    if not NOTES.is_file() or NOTES.is_symlink() or not NOTES.read_text(encoding="utf-8").strip():
        raise PublishError("Expected ci/release-notes.md")
    remote = api(f"git/commits/{commit}")
    if not isinstance(remote, dict) or remote.get("sha") != commit:
        raise PublishError("The tested commit is unavailable in the release repository")
    check_tag(tag, commit)
    release = find_release(tag)
    if release is None:
        args = [*RELEASE, "create", tag, *REPO_ARG, "--draft", "--target", commit,
                "--title", f"runfob {tag}", "--notes-file", str(NOTES)]
        if "-" in tag:
            args.append("--prerelease")
        run(args, "Creating the GitHub draft")
        # A newly created draft may not appear in the release list immediately.
        # Retry only the read. A second create could leave competing drafts.
        for attempt in range(ATTEMPTS):
            release = find_release(tag)
            if release is not None or attempt + 1 == ATTEMPTS:
                break
            time.sleep(2**attempt)
    return check_release(release, tag, commit)


def inventory(release_id, expected, *, complete=False):
    records = rows(api(f"releases/{release_id}/assets?per_page=100", pages=True))
    result = {}
    ids = set()
    for item in records:
        name = item.get("name")
        asset_id = number(item.get("id"))
        if not isinstance(name, str) or name not in expected or name in result or asset_id in ids:
            raise PublishError("Unexpected or duplicate GitHub release asset")
        local = expected[name]
        if (item.get("state") != "uploaded" or type(item.get("size")) is not int
                or item["size"] != local.size or item.get("digest") != "sha256:" + local.digest):
            raise PublishError(f"GitHub asset {name} has unexpected state, size or digest")
        ids.add(asset_id)
        result[name] = asset_id
    if complete and result.keys() != expected.keys():
        raise PublishError("GitHub release is missing assets")
    return result


def upload(directory, name, release_id, tag, commit, expected):
    for attempt in range(ATTEMPTS):
        check_tag(tag, commit)
        check_release(api(f"releases/{release_id}"), tag, commit, release_id)
        try:
            run((*RELEASE, "upload", tag, *REPO_ARG, "--", name), f"Uploading {name}",
                cwd=directory, timeout=TIMEOUT)
            return
        except CommandError:
            # A timeout can hide a successful upload. Reconcile before retrying,
            # and never delete an existing asset, even a failed partial upload.
            check_tag(tag, commit)
            check_release(find_release(tag), tag, commit, release_id)
            if name in inventory(release_id, expected):
                return
            if attempt + 1 == ATTEMPTS:
                raise
            time.sleep(2**attempt)


def verify_download(name, asset_id, expected, raw_flags):
    # Download by numeric ID, never by a URL supplied in remote metadata.
    # Binary data is piped directly into the hash and never reaches a terminal.
    command = (*API, endpoint(f"releases/assets/{asset_id}"), "-H",
               "Accept: application/octet-stream", *raw_flags)
    digest = hashlib.sha256()
    count = 0
    with subprocess.Popen(command, env=environment(True), stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as process:
        timer = threading.Timer(TIMEOUT, process.kill)
        timer.start()
        try:
            for block in iter(lambda: process.stdout.read(1024 * 1024), b""):
                count += len(block)
                if count > expected.size:
                    raise PublishError(f"Downloaded {name} exceeds the expected size")
                digest.update(block)
            if process.wait():
                raise CommandError(f"Downloading {name} failed")
        finally:
            timer.cancel()
            timer.join()
            if process.poll() is None:
                process.kill()
    if count != expected.size or digest.hexdigest() != expected.digest:
        raise PublishError(f"Downloaded {name} differs from the tested bytes")


def publish(directory, version, commit, *, unsigned=False, publish=False):
    if unsigned and publish:
        raise PublishError("An unsigned draft cannot be published")
    if not re.fullmatch("[0-9a-fA-F]{40}", commit):
        raise PublishError("Expected a full 40-digit commit SHA")
    commit = commit.lower()
    tag = "v" + version
    original, expected = local_assets(directory, version, unsigned)
    release_id = open_draft(tag, commit)
    existing = inventory(release_id, expected)
    for name in sorted(expected.keys() - existing.keys()):
        if snapshot(directory) != original:
            raise PublishError("Local files changed before upload")
        print(f"Uploading {name}", flush=True)
        upload(directory, name, release_id, tag, commit, expected)

    check_release(find_release(tag), tag, commit, release_id)
    assets = inventory(release_id, expected, complete=True)
    # New gh versions guard terminal control bytes even for some piped data.
    help_text = run(("gh", "api", "--help"), "Checking gh capabilities")
    raw_flags = ("--allow-escape-sequences",) if b"--allow-escape-sequences" in help_text else ()
    for name, asset_id in sorted(assets.items()):
        print(f"Verifying {name}", flush=True)
        verify_download(name, asset_id, expected[name], raw_flags)

    if snapshot(directory) != original or inventory(release_id, expected, complete=True) != assets:
        raise PublishError("Release assets changed during verification")
    check_release(find_release(tag), tag, commit, release_id)
    check_tag(tag, commit)
    if publish:
        # Address this exact verified draft by ID, even if another tag appears.
        # A draft without an existing tag may become "untagged-..." if the
        # target is sent in a PATCH without its tag_name. Send both together.
        result = api(f"releases/{release_id}", "--method", "PATCH", "-F", "draft=false",
                     "-f", f"tag_name={tag}", "-f", f"target_commitish={commit}", "-F", f"body=@{NOTES}")
        check_release(result, tag, commit, release_id, draft=False)
        check_tag(tag, commit, required=True)
        if inventory(release_id, expected, complete=True) != assets:
            raise PublishError("Published asset IDs differ from the verified draft")
    print(f"{'Published' if publish else 'Verified draft'} {REPO} {tag} at {commit}")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets", required=True, type=Path)
    parser.add_argument("--version", required=True)
    parser.add_argument("--commit", required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--publish", action="store_true", help="publish the verified signed draft")
    mode.add_argument("--unsigned", action="store_true", help="stage only, before adding signatures")
    args = parser.parse_args(argv)
    try:
        publish(args.assets, args.version, args.commit, unsigned=args.unsigned, publish=args.publish)
    except (OSError, ValueError, PublishError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
