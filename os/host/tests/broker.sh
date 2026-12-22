#!/usr/bin/env bash
# Trusted CI only. Build the static broker-smoke example for the image CPU
# and pass an extracted host root containing the provisioned broker account.
set -euo pipefail

if [[ $# != 2 || $EUID != 0 ]]; then
    echo "Usage (as root): $0 EXTRACTED_HOST_ROOT BROKER_SMOKE_BINARY" >&2
    exit 2
fi

root=$(realpath -e -- "$1")
binary=$(realpath -e -- "$2")
[[ $root != / && -f $binary && -x $binary ]]
for dir in tmp proc dev; do
    [[ -d "$root/$dir" && ! -L "$root/$dir" ]]
done

# Everything mounted below is private to this process tree and disappears
# on exit. Only /dev/null is shared. No GitHub connectivity is possible.
exec unshare --mount --pid --fork --mount-proc --net -- bash -euo pipefail -s -- "$root" "$binary" <<'GUEST'
root=$1
mount --bind /proc "$root/proc"
mount -t tmpfs -o mode=1777,nosuid,nodev tmpfs "$root/tmp"
mount -t tmpfs -o mode=755,nosuid,noexec tmpfs "$root/dev"
touch "$root/dev/null"
mount --bind /dev/null "$root/dev/null"
install -m 0755 "$2" "$root/tmp/broker-smoke"
exec env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin chroot "$root" /tmp/broker-smoke
GUEST
