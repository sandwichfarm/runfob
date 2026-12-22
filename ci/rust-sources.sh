#!/usr/bin/env bash
# Bundle locked upstream crate sources and notices without private Cargo settings.
set -euo pipefail
if [[ $# != 1 || ! -d $1 ]]; then
    echo 'Usage: bash ci/rust-sources.sh ASSET_DIR' >&2
    exit 2
fi
scratch=$(mktemp -d "${TMPDIR:-/tmp}/runfob-vendor.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
cargo vendor --locked --versioned-dirs "$scratch/vendor" > /dev/null
cp Cargo.lock "$scratch/"
cargo metadata --locked --format-version 1 | python3 -c '
import json,sys
entries = [p for p in json.load(sys.stdin)["packages"] if p["source"]]
rows = sorted((p["name"], p["version"], p["license"] or p["license_file"] or "see source",
               p["source"]) for p in entries)
print("package", "version", "license", "source", sep="\t")
for row in rows:
    print(*row, sep="\t")
' > "$1/runfob-crates.tsv"
# Use gzip without a stored filename or archive creation time.
tar -C "$scratch" -cf - Cargo.lock vendor | gzip -n -3 > "$1/runfob-crates.tar.gz"
