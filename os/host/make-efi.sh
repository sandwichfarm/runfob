#!/bin/bash
# Called by build.sh. The three self-contained UKIs share a verified root image.
set -euo pipefail
[[ $# == 6 ]] || exit 2
efi=$1 kernel_image=$2 initrd=$3 version=$4 work=$5 output=$6
[[ ! -e $output && ! -L $output ]] || { echo 'EFI staging file already exists' >&2; exit 1; }
here=$(cd -- "$(dirname -- "$0")" && pwd -P)
tree="$work/esp"
mkdir -p "$tree"/{EFI/BOOT,EFI/runfob,loader/entries}
install -m 0644 "$efi/systemd-bootx64.efi" "$tree/EFI/BOOT/BOOTX64.EFI"
install -m 0644 "$here/files/loader.conf" "$tree/loader/loader.conf"
printf 'NAME=runfob\nID=runfob\nPRETTY_NAME=runfob\n' > "$work/os-release"
: > "$work/ukify.conf"
common="boot=runfob rw noresume panic=0 systemd.gpt_auto=0 rd.systemd.gpt_auto=0 systemd.getty_auto=no systemd.firstboot=off systemd.show_status=false console=tty0 console=ttyS0,115200 vt.default_utf8=1 quiet"
for mode in usb safe ram; do
    cmdline="$common runfob.mode=$mode"
    case "$mode" in
        usb) order=1 title='Run from USB' ;;
        safe) order=2 title='Run from USB (safe graphics)' cmdline="$cmdline nomodeset" ;;
        ram) order=3 title='Run from memory' ;;
    esac
    ukify build --config="$work/ukify.conf" --efi-arch=x64 --stub="$efi/linuxx64.efi.stub" \
        --linux="$kernel_image" --initrd="$initrd" --uname="$version" \
        --os-release="@$work/os-release" --cmdline="$cmdline" --output="$tree/EFI/runfob/$mode.efi"
    printf 'title %s\nsort-key runfob-%s\nefi /EFI/runfob/%s.efi\n' \
        "$title" "$order" "$mode" > "$tree/loader/entries/runfob-$mode.conf"
done
find "$tree" -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
payload=$(du -sb "$tree" | cut -f1)
mib=$(( (payload / 1048576 / 8 + 3) * 8 ))
(( mib >= 64 )) || mib=64
(( mib < 2048 )) || { echo 'EFI partition exceeds release size budget' >&2; exit 1; }
truncate -s "${mib}M" "$output"
mkfs.vfat --invariant -F 32 -S 512 -n RUNFOB_EFI "$output"
mcopy -i "$output" -m -s "$tree/EFI" "$tree/loader" ::/
for path in EFI/BOOT/BOOTX64.EFI EFI/runfob/{usb,safe,ram}.efi loader/loader.conf loader/entries/runfob-{usb,safe,ram}.conf; do
    mcopy -i "$output" "::/$path" - | cmp "$tree/$path" -
done
fsck.vfat -n "$output"
