"""Cross-check every static plan against the verified release CLI in read-only mode."""
from __future__ import annotations

import itertools
import json
import subprocess
import sys
from pathlib import Path

TOOLS = ("node", "python", "rust", "native")
WORKERS = ("auto", "1", "2", "4")


def choices():
    for flags in itertools.product((False, True), repeat=len(TOOLS)):
        selected = tuple(tool for tool, enabled in zip(TOOLS, flags) if enabled)
        for delivery, workers in itertools.product(("preload", "download"), WORKERS):
            yield selected, delivery, workers


def verify(catalog, manifest, preview):
    if catalog["version"] != 1 or catalog["releaseVersion"] != manifest["version"]:
        raise ValueError("Planning API does not match the release")
    parts = {item["id"]: item for item in manifest["components"]}
    if catalog["runnerVersion"] != parts["worker"]["version"] or catalog["toolkitVersions"] != {
        name: parts[name]["version"] for name in TOOLS
    }:
        raise ValueError("Wrong versions in the planning API")
    expected = set(choices())
    for plan in catalog["plans"]:
        combination = tuple(plan["tools"]), plan["delivery"], plan["workers"]
        if combination not in expected:
            raise ValueError("Unexpected or duplicate USB plan")
        expected.remove(combination)
        tools, delivery, workers = combination
        names = ",".join(tools) or "none"
        options = ["--tools", names, "--delivery", delivery, "--workers", workers]
        if plan["command"] != " ".join(["runfob", "setup", *options]):
            raise ValueError("Unexpected setup command")
        boot = sum(parts[name]["bytes"] for name in ("worker", *tools)) if delivery == "download" else 0
        if plan["downloadPerBootBytes"] != boot:
            raise ValueError("Wrong boot download for " + plan["command"])
        # Never pass the site's command to a shell. Only invoke the offline
        # subcommand, with flags from the fixed set of browser choices.
        report = preview(options)
        if f"({plan['onUsbBytes']} bytes minimum)" not in report or (
            f"Worker limit  {workers}" not in report.splitlines()
        ):
            raise ValueError("CLI disagrees with " + plan["command"])
    if expected:
        raise ValueError("Incomplete list of USB plans")
    return len(catalog["plans"])


def check(site: Path, release: Path, executable: Path):
    def preview(options):
        return subprocess.run(
            [str(executable.resolve()), "plan", *options, "--release-dir", str(release.resolve())],
            stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=15, encoding="utf-8"
        ).stdout

    catalog = json.loads((site / "api/v1/plans.json").read_bytes())
    manifest = json.loads((release / "release.json").read_bytes())
    count = verify(catalog, manifest, preview)
    print(f"Verified {count} USB plans with runfob {manifest['version']}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("Usage: check_plans.py SITE VERIFIED_RELEASE_DIR VERIFIED_CLI")
    check(*map(Path, sys.argv[1:]))
