#!/usr/bin/env bash
# The signing job receives the two index files, never executables or user data.
set +x
set -euo pipefail
umask 077
key=${RUNFOB_SIGNING_KEY:?Signing key missing}
unset RUNFOB_SIGNING_KEY
if [[ $# != 2 || ! -d $1 || -L $1 || -e $2 || -L $2 ]]; then
    echo 'Usage: ci/sign.sh INPUT_DIRECTORY NEW_SIGNATURE_DIRECTORY' >&2
    exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
pub="$root/signing/release.pub"
pub_hex=$(openssl pkey -pubin -in "$pub" -outform DER | tail -c 32 | od -An -v -tx1 | tr -d '[:space:]')
if [[ ${#pub_hex} != 64 || "$pub_hex" != "$(cat "$root/signing/public.hex")" ]]; then
    echo 'The public signing key and the pinned client key disagree.' >&2
    exit 1
fi
for name in release.json SHA256SUMS; do
    if [[ ! -s "$1/$name" || ! -f "$1/$name" || -L "$1/$name" ]]; then
        echo "Expected a nonempty regular file for $name." >&2
        exit 1
    fi
done
mkdir -m 700 -- "$2"
for name in release.json SHA256SUMS; do
    printf '%s\n' "$key" | openssl pkeyutl -sign -inkey /dev/stdin -rawin \
        -in "$1/$name" -out "$2/$name.sig"
    openssl pkeyutl -verify -pubin -inkey "$pub" -rawin \
        -in "$1/$name" -sigfile "$2/$name.sig"
done
unset key
