#!/bin/bash
# Produce a pristine, trusted builder-local tarball. Contains no project code or credentials.
set -euo pipefail
export LC_ALL=C DEBIAN_FRONTEND=noninteractive TZ=Etc/UTC
[[ $# == 1 && -n "$1" && ! -e "$1" && ! -L "$1" ]] || {
    echo 'Usage: make-base.sh PATH-TO-NEW-TAR' >&2
    exit 2
}
(( EUID == 0 )) || { echo 'Build inside a disposable Debian 13 VM as root.' >&2; exit 1; }

packages=(
    linux-image-amd64 initramfs-tools busybox-static cryptsetup-bin dmsetup
    systemd-sysv systemd-boot-efi systemd-timesyncd dbus udev kmod libudev1
    coreutils util-linux mount bash passwd procps python3 tzdata ca-certificates zstd
    iproute2 nftables network-manager wpasupplicant wireless-regdb rfkill
    console-setup kbd alsa-utils alsa-ucm-conf
    amd64-microcode intel-microcode firmware-linux-free
    firmware-iwlwifi firmware-realtek firmware-atheros firmware-brcm80211
    firmware-mediatek firmware-amd-graphics firmware-intel-graphics firmware-sof-signed
)
mirrors=(
    "deb https://deb.debian.org/debian trixie main non-free-firmware"
    "deb https://deb.debian.org/debian-security trixie-security main non-free-firmware"
)
RUNFOB_SNAPSHOT=${RUNFOB_SNAPSHOT:-20261220T000000Z}
if [[ $RUNFOB_SNAPSHOT != live ]]; then
    [[ $RUNFOB_SNAPSHOT =~ ^[0-9]{8}T[0-9]{6}Z$ ]] || { echo 'Invalid Debian snapshot timestamp' >&2; exit 2; }
    # Expiry applies to historic Release files. Keep Debian signature checks enabled.
    mirrors=(
        "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/$RUNFOB_SNAPSHOT/ trixie main non-free-firmware"
        "deb [check-valid-until=no] https://snapshot.debian.org/archive/debian-security/$RUNFOB_SNAPSHOT/ trixie-security main non-free-firmware"
    )
fi

tmp=$(mktemp -d -- "$(dirname -- "$1")/.runfob-base.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
# The hooks run in mmdebstrap's shell. Its first argument is the chroot path.
# shellcheck disable=SC2016
mmdebstrap --mode=root --variant=minbase --architectures=amd64 --format=tar \
    --aptopt='Acquire::Retries "4"' \
    --aptopt='APT::Install-Recommends "false"' \
    --include="$(IFS=,; echo "${packages[*]}")" \
    --essential-hook='mkdir -p "$1/etc/initramfs-tools/conf.d"' \
    --essential-hook='printf "%s\n" MODULES=list BUSYBOX=y RESUME=none COMPRESS=zstd COMPRESSLEVEL=5 > "$1/etc/initramfs-tools/conf.d/runfob"' \
    --customize-hook="printf '%s\\n' '$RUNFOB_SNAPSHOT' > \"\$1/etc/runfob-snapshot\"" \
    --customize-hook='rm -f "$1/etc/resolv.conf" "$1/var/lib/dbus/machine-id" "$1/var/lib/systemd/random-seed"' \
    --customize-hook=': > "$1/etc/machine-id"' \
    trixie "$tmp/base.tar" "${mirrors[@]}"
mv -- "$tmp/base.tar" "$1"
