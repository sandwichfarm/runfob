#!/bin/bash
# Build the public partitions. No device discovery, partitioning, writes to USB, or user profile.
# Debian 13 builder packages (amd64, or with a working amd64 binfmt interpreter):
#   mmdebstrap debian-archive-keyring ca-certificates squashfs-tools cryptsetup-bin
#   systemd-ukify dosfstools mtools python3 binutils initramfs-tools-core zstd xz-utils
# For assembly iterations only, set RUNFOB_BASE_TAR to a trusted local make-base.sh
# output. Verify the resulting images without root using tests/verify-image.py DIR.
set -euo pipefail
export LC_ALL=C TZ=UTC DEBIAN_FRONTEND=noninteractive
umask 022
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(cd -- "$here/../.." && pwd -P)
usage() {
    echo 'Usage: os/host/build.sh --out DIR --bin-dir DIR' >&2
    exit 2
}
out='' bins=''
while (( $# )); do
    case "$1" in
        --out) out=${2:?missing output directory} ;;
        --bin-dir) bins=${2:?missing binaries directory} ;;
        *) usage ;;
    esac
    shift 2
done
[[ -n $out && -n $bins ]] || usage
(( EUID == 0 )) && [[ $(uname -s) == Linux ]] || {
    echo 'Run as root inside a disposable Debian 13 builder.' >&2
    exit 1
}
for command in mksquashfs veritysetup mkfs.vfat mcopy ukify chroot unshare readelf python3; do
    command -v "$command" >/dev/null || { echo "Missing builder command $command" >&2; exit 1; }
done
mkdir -p "$out"
out=$(realpath -- "$out")
bins=$(realpath -- "$bins")
for name in runfob-host runfob-console; do
    grep -q 'Machine:.*X86-64' <<< "$(readelf -h "$bins/$name")" || {
        echo "$name must be a Linux amd64 executable" >&2
        exit 1
    }
done
slots=${RUNFOB_SLOT_DIR:-$repo/os/isolation}
for file in "$slots/runfob-slot" "$slots/worker.py" "$repo"/crates/gui/fonts/{IBM-Plex,Space-Grotesk}-OFL.txt; do
    [[ -s $file ]] || { echo "Required host input missing: $file" >&2; exit 1; }
done

work=$(mktemp -d -- "${RUNFOB_WORKDIR:-/var/tmp}/runfob-host.XXXXXXXX")
trap 'rm -rf --one-file-system -- "$work"' EXIT
base=${RUNFOB_BASE_TAR:-}
if [[ -z $base ]]; then
    base="$work/base.tar"
    "$here/make-base.sh" "$base"
fi
# Only use a trusted base created by make-base.sh, never an installer-supplied tarball.
root="$work/root"
mkdir "$root" "$work/release"
tar -xpf "$base" --numeric-owner --xattrs --acls -C "$root"
[[ -n ${RUNFOB_BASE_TAR:-} ]] || rm "$base"
release="$work/release"
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1797724800}
[[ $SOURCE_DATE_EPOCH =~ ^[0-9]{1,10}$ ]] || { echo 'Invalid SOURCE_DATE_EPOCH' >&2; exit 2; }
kernels=("$root"/boot/vmlinuz-*-amd64)
[[ ${#kernels[@]} == 1 && -s ${kernels[0]} ]] || { echo 'Expected exactly one amd64 kernel' >&2; exit 1; }
kernel=${kernels[0]##*/vmlinuz-}
echo "Configuring Debian amd64 ($kernel)"
[[ $(chroot "$root" dpkg --print-architecture) == amd64 ]] || {
    echo 'A working amd64 binfmt interpreter is required for cross-building.' >&2
    exit 1
}
install -m 0755 "$bins/runfob-host" "$bins/runfob-console" "$root/usr/bin/"
install -Dm 0755 "$slots/runfob-slot" "$root/usr/lib/runfob/slot"
install -Dm 0644 "$slots/worker.py" "$root/usr/lib/runfob/worker.py"
install -Dm 0644 -t "$root/usr/share/doc/runfob-console/" "$repo"/crates/gui/fonts/{IBM-Plex,Space-Grotesk}-OFL.txt
install -Dm 0644 -t "$root/etc/systemd/system/" "$here"/files/*.service
install -Dm 0644 -t "$root/etc/udev/rules.d/" "$here"/files/*.rules
install -Dm 0644 "$here/files/NetworkManager.conf" "$root/etc/NetworkManager/conf.d/90-runfob.conf"
install -Dm 0644 "$here/files/nftables.conf" "$root/etc/nftables.conf"
install -Dm 0755 "$here/files/configure" "$root/tmp/runfob-configure"
chroot "$root" /tmp/runfob-configure
rm "$root/tmp/runfob-configure"
for name in runfob-host runfob-console; do
    if grep -q 'INTERP' <<< "$(readelf -l "$bins/$name")"; then
        links=$(chroot "$root" ldd "/usr/bin/$name")
        if grep -Fq 'not found' <<< "$links"; then
            echo "$links" >&2
            exit 1
        fi
    fi
done

# Keep firmware and all package copyright files. Exclude temporary caches and boot copies.
rm -rf "$root"/var/{cache/apt,lib/apt/lists,log}/* "$root"/usr/share/{man,info,locale}/*
rm -f "$root"/etc/{passwd,shadow,gshadow,group}- "$root"/var/lib/systemd/random-seed
find "$root/usr/share/doc" -type f \( -name 'changelog*' -o -name 'NEWS*' \) -delete
# shellcheck disable=SC2016
chroot "$root" dpkg-query -W -f='${binary:Package}\t${Version}\n' | sort > "$release/host.packages.tsv"
# shellcheck disable=SC2016
chroot "$root" dpkg-query -W -f='${source:Package}\t${source:Version}\n' | sort -u > "$release/host.sources.tsv"

host="$release/host.squashfs"
env -u SOURCE_DATE_EPOCH mksquashfs "$root" "$host" -noappend -no-progress \
    -processors "${RUNFOB_THREADS:-2}" -comp zstd -Xcompression-level 8 -b 262144 \
    -mkfs-time "$SOURCE_DATE_EPOCH" -all-time "$SOURCE_DATE_EPOCH" -e boot
data_bytes=$(stat -c %s "$host")
(( data_bytes > 0 && data_bytes % 4096 == 0 )) || { echo 'Unaligned SquashFS' >&2; exit 1; }
blocks=$((data_bytes / 4096))
salt=$(sha256sum "$host" | cut -d' ' -f1)
verity=(veritysetup --no-superblock --salt "$salt" --data-block-size 4096 --hash-block-size 4096 --hash sha256)
"${verity[@]}" --root-hash-file "$work/root.hash" format "$host" "$work/tree"
hash=$(cat "$work/root.hash")
[[ $hash =~ ^[a-f0-9]{64}$ ]] || { echo 'No SHA-256 root hash' >&2; exit 1; }
"${verity[@]}" verify "$host" "$work/tree" "$hash"
cat "$work/tree" >> "$host"
bytes=$(stat -c %s "$host")
(( bytes > data_bytes && bytes < 2147483648 )) || { echo 'Host exceeds the release size budget' >&2; exit 1; }
digest=$(sha256sum "$host" | cut -d' ' -f1)

# Put expected image dimensions and hashes inside the initrd, outside the mutable GPT.
install -Dm 0755 "$here/initramfs/hook" "$root/etc/initramfs-tools/hooks/runfob"
install -Dm 0755 "$here/initramfs/runfob" "$root/etc/initramfs-tools/scripts/runfob"
install -Dm 0644 "$here/initramfs/modules" "$root/etc/initramfs-tools/modules"
install -Dm 0755 -t "$root/etc/runfob-init/" "$here/initramfs/boot" "$here/initramfs/policy"
cat > "$root/etc/runfob-init/verity.conf" <<CONFIG
DATA_BLOCKS=$blocks
HOST_BYTES=$bytes
HOST_DIGEST=$digest
ROOT_HASH=$hash
SALT=$salt
CONFIG

# Keep transient chroot mounts in a private namespace, including on failure.
unshare --mount --propagation private /bin/bash -euc '
    mount -t proc proc "$1/proc"
    mount --bind /sys "$1/sys"
    mount --bind /dev "$1/dev"
    exec chroot "$1" /usr/sbin/mkinitramfs -m list -o /tmp/runfob-initrd "$2"
' runfob-mkinitramfs "$root" "$kernel"
initrd="$root/tmp/runfob-initrd"
for cpu in GenuineIntel AuthenticAMD; do
    grep -aqF "kernel/x86/microcode/$cpu.bin" "$initrd" || {
        echo "Missing early CPU update bundle for $cpu" >&2
        exit 1
    }
done
"$here/make-efi.sh" "$root/usr/lib/systemd/boot/efi" "${kernels[0]}" "$initrd" "$kernel" "$work" "$release/efi.img"
{
    printf 'architecture=amd64\nkernel=%s\nepoch=%s\n' "$kernel" "$SOURCE_DATE_EPOCH"
    printf 'debian_snapshot=%s\n' "$(cat "$root/etc/runfob-snapshot" 2>/dev/null || echo unrecorded)"
    cat "$root/etc/runfob-init/verity.conf"
    dpkg-query -W -f='builder.${binary:Package}=${Version}\n' \
        mmdebstrap systemd-ukify squashfs-tools cryptsetup-bin mtools dosfstools
} > "$release/host.build.txt"
python3 "$here/sidecars.py" "$release" "$kernel"
(cd "$release" && sha256sum efi.img efi.json host.squashfs host.json host.packages.tsv host.sources.tsv host.build.txt > host.SHA256SUMS)
install -m 0644 "$release"/* "$out/"
(cd "$out" && sha256sum -c host.SHA256SUMS)
