"""Publish a ci/site.mjs output to the fixed runfob Bunny Storage zone."""
from __future__ import annotations

import hashlib
import os
import re
import stat
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from http.client import HTTPException, HTTPSConnection
from pathlib import Path
from urllib.parse import quote

HOST = "storage.bunnycdn.com"
ZONE = "/runfob-sandwichfarm/"
ATTEMPTS = 3
WORKERS = 8
INSTALLERS = {"get", "ps"}
PUBLIC = INSTALLERS | {
    "index.html", "index.md", "llms.txt", "llms-full.txt", "sitemap.xml", "robots.txt",
    "social.png", "apple-touch-icon.png", "brand/runfob.svg", "docs/runfob.svg",
    "docs/hashmap.json", "docs/vp-icons.css", "docs/llms.txt", "docs/sitemap.xml",
    ".well-known/ai-catalog.json", ".well-known/api-catalog", ".well-known/agent-skills/index.json",
    ".well-known/agent-skills/runfob-plan/SKILL.md", "api/v1/plans.json", "api/openapi.json",
}
SPECIAL_TYPES = {
    ".well-known/api-catalog": 'application/linkset+json; profile="https://www.rfc-editor.org/info/rfc9727"',
    ".well-known/ai-catalog.json": "application/ai-catalog+json",
    "api/openapi.json": "application/vnd.oai.openapi+json",
}
ASSET_TYPES = {".css", ".js", ".svg", ".png", ".webp", ".woff", ".woff2"}
CONTENT_TYPES = {
    ".html": "text/html; charset=utf-8",
    ".md": "text/markdown; charset=utf-8",
    ".txt": "text/plain; charset=utf-8",
    ".xml": "application/xml; charset=utf-8",
    ".json": "application/json",
    ".css": "text/css; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".webp": "image/webp",
    ".woff": "font/woff",
    ".woff2": "font/woff2",
}


class UploadError(Exception):
    """Only public filenames and sanitized diagnostics should reach deployment logs."""


def public_file(name: str) -> bool:
    if name in PUBLIC:
        return True
    # VitePress publishes the lost-credential guide and its hydration chunks.
    if re.fullmatch(r"docs/(?:credentials\.(?:md|html)|assets/credentials\.md\.[\w-]+(?:\.lean)?\.js)", name):
        return True
    if re.search(r"(^|[./_ -])(secrets?|tokens?|credentials?|private|passwords?|api[-_]?key)([./_ -]|$)",
                 name, re.IGNORECASE):
        return False
    if name.startswith(("_astro/", "docs/assets/")):
        return Path(name).suffix in ASSET_TYPES
    return bool(re.fullmatch(r"docs/[a-z0-9-]+\.(?:html|md)|(?:docs/)?licenses/[a-z0-9-]+\.txt", name))


def snapshot(root: Path) -> dict[str, bytes]:
    """Check the entire public tree before making the first request."""
    if not stat.S_ISDIR(root.lstat().st_mode):
        raise UploadError("Expected a site directory, not a link")
    files = {}

    def visit(directory: Path) -> None:
        for path in directory.iterdir():
            hidden = path.name.startswith(".") and path != root / ".well-known"
            if hidden or "\\" in path.name or not path.name.isprintable():
                raise UploadError("Hidden or unsafe path in the site directory")
            info = path.lstat()
            if stat.S_ISDIR(info.st_mode):
                visit(path)
                continue
            name = path.relative_to(root).as_posix()
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or not public_file(name):
                raise UploadError("Unexpected file or link in the site directory")
            # Refuse a file swapped between the initial check and open.
            with path.open("rb") as stream:
                if not os.path.samestat(info, os.fstat(stream.fileno())):
                    raise UploadError("Site changed during validation")
                files[name] = stream.read()

    visit(root)
    for name in INSTALLERS | {"index.html", "docs/index.html"}:
        if not files.get(name, b"").strip():
            raise UploadError("Missing or empty " + name)
    if any(b"@@" in files[name] for name in INSTALLERS):
        raise UploadError("Unresolved installer pins")
    return files


def transfer(method: str, name: str, data: bytes, password: str) -> None:
    path = ZONE + "/".join(quote(part, safe="") for part in name.split("/"))
    headers = {"AccessKey": password, "Accept-Encoding": "identity"}
    sending = method == "PUT"
    if sending:
        suffix = ".txt" if name in INSTALLERS else Path(name).suffix
        headers["Content-Type"] = SPECIAL_TYPES.get(name) or CONTENT_TYPES[suffix]
        headers["Checksum"] = hashlib.sha256(data).hexdigest().upper()

    for attempt in range(ATTEMPTS):
        if attempt:
            time.sleep(2 ** (attempt - 1))
        connection = None
        try:
            connection = HTTPSConnection(HOST, timeout=20)
            # http.client never follows redirects. Only this fixed host receives the key.
            connection.request(method, path, body=data if sending else None, headers=headers)
            with connection.getresponse() as response:
                status = response.status
                if status == (201 if sending else 200):
                    if sending or response.read(len(data) + 1) == data:
                        return
                    reason = "downloaded bytes differ"
                else:
                    reason = f"HTTP {status}"
                    transient = status in (408, 429, 500, 502, 503, 504) or (method == "GET" and status == 404)
                    if not transient:
                        raise UploadError(f"{method} {name}: {reason}")
        except (HTTPException, OSError) as exc:
            # Server response text and raw exceptions can contain sensitive data.
            reason = type(exc).__name__
        finally:
            if connection is not None:
                connection.close()
    raise UploadError(f"{method} {name}: {reason} after {ATTEMPTS} attempts")


def publish(files: dict[str, bytes], password: str) -> None:
    def verified(name: str) -> None:
        transfer("PUT", name, files[name], password)
        transfer("GET", name, files[name], password)

    html = {name for name in files if name.endswith(".html")}
    phases = [files.keys() - html - INSTALLERS, html, INSTALLERS]
    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        # A failed verification leaves the next publication phase untouched.
        for names in phases:
            pending = [pool.submit(verified, name) for name in sorted(names)]
            try:
                for future in as_completed(pending):
                    future.result()
            except BaseException:
                for future in pending:
                    future.cancel()
                raise


def main(args: list[str]) -> int:
    if len(args) != 1:
        print("Usage: python3 -I ci/upload.py DIR", file=sys.stderr)
        return 2
    password = os.environ.get("BUNNY_STORAGE_PASSWORD", "")
    if not password or not password.isascii() or not password.isprintable() or password != password.strip():
        print("Set BUNNY_STORAGE_PASSWORD to the storage zone password.", file=sys.stderr)
        return 2
    try:
        files = snapshot(Path(args[0]))
        publish(files, password)
    except UploadError as exc:
        print(f"Upload failed: {exc}", file=sys.stderr)
        return 1
    except OSError as exc:
        print(f"Site I/O failed: {type(exc).__name__}", file=sys.stderr)
        return 1
    print(f"Uploaded and verified {len(files)} files.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
