"""Check the exact bytes visitors see and the representations selected by the CDN."""
from __future__ import annotations

import sys
import time
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPException, HTTPSConnection
from pathlib import Path
from urllib.parse import quote

HOST = "runfob.sandwich.farm"
ORIGIN = "https://" + HOST
TYPES = {
    "get": "text/plain", "ps": "text/plain",
    ".well-known/api-catalog": "application/linkset+json",
    ".well-known/ai-catalog.json": "application/ai-catalog+json",
    "api/openapi.json": "application/vnd.oai.openapi+json",
    ".json": "application/json", ".md": "text/markdown", ".html": "text/html",
    ".txt": "text/plain", ".css": "text/css",
}
REQUIRED = {
    "get", "ps", "index.html", "index.md", "llms.txt", "llms-full.txt", "robots.txt", "sitemap.xml",
    "docs/index.html", "docs/index.md", "docs/404.html", "docs/llms.txt", "docs/sitemap.xml",
    ".well-known/api-catalog", ".well-known/ai-catalog.json", ".well-known/agent-skills/index.json",
    ".well-known/agent-skills/runfob-plan/SKILL.md", "api/openapi.json", "api/v1/plans.json",
}


def fetch(route, accept, limit):
    # No credentials, third-party URLs or automatic redirects.
    conn = HTTPSConnection(HOST, timeout=15)
    try:
        conn.request("GET", quote(route), headers={"Accept": accept, "Accept-Encoding": "identity"})
        response = conn.getresponse()
        return response.status, response.headers, response.read(limit)
    finally:
        conn.close()


def validate(key, expected, code, headers, body, alternate=False, missing=False):
    if alternate:
        location = ORIGIN + "/" + key.removesuffix(".html") + ".md"
        if code != 302 or headers.get("Location") != location:
            raise ValueError("unexpected Markdown redirect")
    elif missing:
        if code != 404 or body.rstrip(b"\n") != expected.rstrip(b"\n"):
            raise ValueError("expected branded 404")
        return
    else:
        if code != 200 or body != expected:
            raise ValueError(f"status {code} or unexpected bytes")
        mime = headers.get_content_type()
        required = TYPES.get(key) or TYPES.get(Path(key).suffix)
        if (required and mime != required) or (key.endswith(".js") and "javascript" not in mime):
            raise ValueError("unexpected content type")
        if headers.get("X-Content-Type-Options") != "nosniff":
            raise ValueError("missing nosniff")
        if key in {".well-known/api-catalog", "api/openapi.json", "api/v1/plans.json"}:
            if headers.get("Access-Control-Allow-Origin") != "*":
                raise ValueError("public API is missing its cross-origin header")
    if key.endswith((".html", ".md")):
        vary = {part.strip().lower() for h in headers.get_all("Vary", []) for part in h.split(",")}
        if "accept" not in vary:
            raise ValueError("missing Vary: Accept")


def verify(files):
    if not REQUIRED.issubset(files):
        raise ValueError("Incomplete public site")
    routes = [("/" + key, key, "*/*") for key in sorted(files)]
    routes.extend([("/", "index.html", "*/*"), ("/docs/", "docs/index.html", "*/*")])
    for route, key, _ in list(routes):
        if key.endswith(".html") and key.removesuffix(".html") + ".md" in files:
            routes.append((route, key, "text/markdown"))
    missing_route = "/docs/no-such-runfob-guide"
    routes.append((missing_route, "docs/404.html", "text/html"))

    def check(item):
        route, key, accept = item
        expected = files[key]
        for attempt in range(4):
            try:
                reply = fetch(route, accept, len(expected) + 32)
                validate(key, expected, *reply, alternate=accept == "text/markdown", missing=route == missing_route)
                return
            except (OSError, HTTPException, ValueError) as error:
                if attempt == 3:
                    raise RuntimeError(f"Public check failed for {route} ({accept})") from error
                time.sleep(2 ** attempt)

    with ThreadPoolExecutor(max_workers=5) as pool:
        list(pool.map(check, routes))
    return len(routes)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: check_site.py ASSEMBLED_SITE")
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from upload import snapshot

    count = verify(snapshot(Path(sys.argv[1])))
    print(f"Verified {count} public responses from {HOST}")
