#!/bin/bash
# Run from the checkout root. Only sanitized harness evidence goes under OUT.
set -euo pipefail
umask 077

usage() {
    echo 'Usage: bash ci/boot.sh boot|offline|media|controls|all|download CLI FIXTURE ASSETS OUT' >&2
    exit 2
}

[[ $# == 5 ]] || usage
suite=$1 cli=$2 fixture=$3 assets=$4 out=$5
delivery=preload tools=node,python,rust,native
case "$suite" in
    boot|controls) ;;
    offline|download) delivery=download ;;
    media) tools=none ;;
    all)
        # Never enable networking as a side effect of the pre-publication tests.
        for part in boot offline media controls; do
            "$BASH" "$0" "$part" "$cli" "$fixture" "$assets" "$out"
        done
        exit 0 ;;
    *) usage ;;
esac

# A bare filename names a supplied binary in the checkout, never one on PATH.
[[ $cli == */* ]] || cli=./$cli
[[ $fixture == */* ]] || fixture=./$fixture
[[ -f $cli && -x $cli && -f $fixture && -x $fixture && -d $assets && -n $out ]] || usage

scratch=$(mktemp -d "${TMPDIR:-/tmp}/runfob-boot.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
export TMPDIR="$scratch"
vault=$scratch/profile.bin
image=$scratch/drive.img
"$fixture" "$vault" "$delivery" "$tools"
"$cli" image --release-dir "$assets" --vault "$vault" --output "$image" \
    --delivery "$delivery" --tools "$tools"

exercise() {
    local mode=$1 scenario=$2
    shift 2
    echo "Testing $suite / $mode / $scenario"
    python3 tests/boot/run.py --image "$image" --mode "$mode" --scenario "$scenario" \
        --out "$out/$suite/$mode-$scenario" "$@"
}

case "$suite" in
    download)
        # This needs a published release. The fixture has no valid credentials.
        for mode in usb safe ram; do exercise "$mode" download --allow-network; done ;;
    boot|offline)
        # A preloaded RAM boot also detaches the USB before exercising Settings.
        for mode in usb safe ram; do exercise "$mode" "$suite" --screenshot; done
        if [[ $suite == boot ]]; then exercise ram low-memory; fi ;;
    media)
        for scenario in corrupt-root corrupt-meta corrupt-vault corrupt-worker \
                        duplicate early-removal media-lost; do
            exercise usb "$scenario"
        done ;;
    controls)
        # Gamepad requires a QEMU build with usb-redir support.
        for scenario in save audio gamepad wrong-passphrase; do
            exercise safe "$scenario" --screenshot
        done ;;
esac
