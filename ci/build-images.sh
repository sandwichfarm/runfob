#!/bin/bash
# Container entrypoint. Mount the checkout read-only at /src.
set -euo pipefail
umask 022

usage() {
    echo 'Usage: runfob-builder host|packs|sources' >&2
    exit 2
}

[[ $# == 1 ]] || usage
case "$1" in
    host|packs|sources) ;;
    *) usage ;;
esac

shopt -s nullglob dotglob
existing=(/out/*)
if [[ ! -d /out || ! -w /out || ${#existing[@]} != 0 ]]; then
    echo 'Mount an empty, writable directory at /out for each build.' >&2
    exit 1
fi

case "$1" in
    host)
        # Verify as an unprivileged user before publishing any boot files.
        stage=$(mktemp -d /var/tmp/runfob-check.XXXXXXXX)
        trap 'rm -rf --one-file-system -- "$stage"' EXIT
        chmod 0755 "$stage"
        /src/os/host/build.sh --out "$stage" --bin-dir /bins
        setpriv --reuid=nobody --regid=nogroup --clear-groups --no-new-privs \
            python3 -I /src/os/host/tests/verify-image.py "$stage"
        mv -- "$stage"/* /out/
        ;;
    packs)
        exec /src/os/packs/build.sh --out /out
        ;;
    sources)
        exec python3 -I /src/os/packs/sources.py --input /lists --out /out
        ;;
esac
