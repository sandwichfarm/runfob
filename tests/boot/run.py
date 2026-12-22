#!/usr/bin/env python3
"""Boot a runfob image under UEFI. Networking requires an explicit download or live test."""

import argparse
import json
from pathlib import Path
import resource
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
import zlib

from boot_media import Failure, digest, firmware, prepare, require, snapshot, verify_save
from boot_vm import Machine

SCENARIOS = (
    "boot", "offline", "wrong-passphrase", "corrupt-vault", "corrupt-meta",
    "corrupt-root", "corrupt-worker", "duplicate", "low-memory", "early-removal", "detach",
    "media-lost", "save", "audio", "gamepad", "download", "live",
)


def arguments(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", type=Path, required=True, help="ordinary file created with runfob image")
    parser.add_argument("--mode", choices=("usb", "safe", "ram"), default="usb")
    parser.add_argument("--scenario", choices=SCENARIOS, default="boot")
    parser.add_argument("--out", type=Path, required=True, help="empty directory for sanitized evidence")
    parser.add_argument("--timeout", type=int, default=900, help="total VM time in seconds, including hold")
    parser.add_argument("--memory", type=int, help="guest MiB, usually determined by mode")
    parser.add_argument("--cpus", type=int, help="guest CPUs (4 for live, 2 for low memory, 3 otherwise)")
    parser.add_argument("--accel", choices=("auto", "kvm", "tcg"), default="auto")
    parser.add_argument("--ovmf-code", type=Path)
    parser.add_argument("--ovmf-vars", type=Path)
    parser.add_argument("--screenshot", action="store_true", help="save the offline dashboard after unlock")
    parser.add_argument("--allow-network", action="store_true", help="required for download and live tests")
    parser.add_argument("--hold", type=int, default=0, help="extra seconds to stay open after live jobs")
    parser.add_argument("--jobs", type=int, default=2, help="number of sequential jobs for live proof")
    args = parser.parse_args(argv)
    live = args.scenario == "live"
    if (args.scenario in ("live", "download")) != args.allow_network:
        parser.error("networking requires --scenario live or download and --allow-network")
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if args.hold < 0 or args.hold >= args.timeout or (args.hold and not live):
        parser.error("--hold is for live tests and must be shorter than --timeout")
    if not 1 <= args.jobs <= 100 or (not live and args.jobs != 2):
        parser.error("--jobs must be 1..100 and is for live tests only")
    if args.allow_network and args.screenshot:
        parser.error("screenshots are disabled for network tests")
    if args.scenario in ("low-memory", "detach") and args.mode != "ram":
        parser.error("low-memory and detach require --mode ram")
    if args.scenario in ("media-lost", "save") and args.mode == "ram":
        parser.error("media-lost and save require USB or safe mode")
    if args.memory is None:
        if args.scenario == "low-memory":
            args.memory = 2048
        elif args.allow_network or args.mode == "ram" or args.scenario == "offline":
            args.memory = 8192
        else:
            args.memory = 6144
    if args.cpus is None:
        args.cpus = {"low-memory": 2, "live": 4}.get(args.scenario, 3)
    if not 512 <= args.memory <= 65536 or not 1 <= args.cpus <= 64:
        parser.error("expected 512..65536 MiB and 1..64 CPUs")
    return args


def frame_pixels(ppm):
    magic, dims, maxval, pixels = ppm.split(b"\n", 3)
    width, height = map(int, dims.split())
    require(magic == b"P6" and maxval == b"255" and 0 < width <= 8192 and 0 < height <= 8192
            and len(pixels) == width * height * 3, "Invalid QEMU frame")
    return width, height, pixels


def write_png(path, ppm):
    """Convert a post-unlock QEMU PPM frame without external programs."""
    width, height, pixels = frame_pixels(ppm)

    def chunk(name, data):
        return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))

    stride = width * 3
    rows = b"".join(b"\0" + pixels[i:i + stride] for i in range(0, len(pixels), stride))
    with path.open("xb") as file:
        file.write(b"\x89PNG\r\n\x1a\n")
        file.write(chunk(b"IHDR", struct.pack(">2I5B", width, height, 8, 2, 0, 0, 0)))
        file.write(chunk(b"IDAT", zlib.compress(rows)))
        file.write(chunk(b"IEND", b""))


def probe_prompt(vm):
    vm.key("f2")
    vm.expect("layout de")
    vm.key("f1")
    vm.expect("layout us")
    vm.pause(0.5)
    before = vm.frame()
    samples = []
    for letter in ("w", "i"):
        for _ in range(8):
            vm.key(letter)
        vm.pause(0.25)
        samples.append(vm.frame())
        for _ in range(8):
            vm.key("backspace")
    # Two equal-length strings must draw the same mask. Allow a blinking cursor.
    first, second = samples
    require(len(first) == len(second) == len(before), "Display changed size while entering text")
    changes = sum(a != b for a, b in zip(before, first))
    mismatch = sum(a != b for a, b in zip(first, second))
    require(changes >= 90 and mismatch * 3 < changes, "Could not verify passphrase masking")
    vm.trace.record("masked input verified")


def check_dashboard(vm, output, safe=False, gamepad=False):
    # An idle clock or CPU graph can change independently. Require a patch that
    # changes upon opening Settings and returns to its former state on Escape.
    vm.pause(4)
    original = vm.frame()
    if gamepad:
        vm.button("start")
    else:
        vm.key("s")
    vm.pause(3)
    settings = vm.frame()
    if gamepad:
        vm.button("back")
    else:
        vm.key("esc")
    vm.pause(3)
    restored = vm.frame()
    if output:
        write_png(output / "dashboard.png", original)
        write_png(output / "settings.png", settings)
        write_png(output / "restored.png", restored)
    frames = [frame_pixels(ppm) for ppm in (original, settings, restored)]
    require(len({(w, h) for w, h, _ in frames}) == 1, "Dashboard changed size")
    original, settings, restored = [pixels for _, _, pixels in frames]
    sample = range(0, len(original), 21)
    # An antialiased dashboard has many shades. A Linux text console has a
    # 16-color palette, with some headroom here for the inverted cursor.
    for _, _, pixels in frames:
        colors = {pixels[i:i + 3] for i in sample}
        require((len(colors) <= 32) == safe, "Unexpected dashboard graphics mode")
    vm.trace.record("text dashboard" if safe else "graphical dashboard")
    reverted = sum(original[i:i + 3] == restored[i:i + 3] != settings[i:i + 3] for i in sample)
    require(reverted * 500 >= len(sample), "Settings did not open and close on the display")
    vm.trace.record("settings opened and closed")


def expect_runtime(vm, event):
    # The first network poll can complete just after dashboard startup.
    # Trace coalesces repeated "waiting" reports into one asynchronous event.
    if vm.expect(event, "waiting for network") != event:
        vm.expect(event)


def audible_samples(path):
    """Count active 16-bit samples while QEMU still owns the WAV length fields."""
    if not path.exists():
        return 0
    with path.open("rb") as sound:
        header = sound.read(44)
        if not header:
            return 0
        require(header[:4] == b"RIFF" and header[8:16] == b"WAVEfmt "
                and header[20:28] == struct.pack("<HHI", 1, 2, 48000)
                and header[34:40] == b"\x10\0data", "Unexpected QEMU audio format")
        count = 0
        for data in iter(lambda: sound.read(65536), b""):
            count += sum(abs(value) > 8 for value, in struct.iter_unpack("<h", data))
        return count


def probe_audio(vm):
    path = vm.directory / "cue.wav"

    def navigate():
        for key in ("s", "esc"):
            vm.key(key)
            vm.pause(1.5)

    vm.pause(2)
    baseline = audible_samples(path)
    vm.key("m")
    vm.pause(3)
    navigate()
    vm.key("m")
    vm.pause(2)
    active = audible_samples(path)
    require(active >= baseline + 200, "No audible dashboard cue after enabling sound")
    vm.trace.record("dashboard sound enabled")
    navigate()
    require(audible_samples(path) == active, "Dashboard still produced sound after muting")
    vm.trace.record("dashboard sound muted")


def save_defaults(vm, args):
    vm.pause(2)
    vm.key("m")
    vm.pause(2)
    vm.key("s")
    vm.pause(1)
    for _ in range(6):
        vm.key("down")
        vm.pause(0.18)
    vm.pause(0.5)
    settings = vm.frame()
    vm.key("ret")
    vm.pause(1)
    prompt = vm.frame()
    require(len(settings) == len(prompt)
            and sum(a != b for a, b in zip(settings[::19], prompt[::19])) * 500 >= len(prompt[::19]),
            "The save prompt did not replace Settings")
    if args.screenshot:
        write_png(args.out / "save-prompt.png", prompt)
    while vm.trace.pending:
        vm.trace.take({"waiting for network"})
    vm.unlock()
    expect_runtime(vm, "defaults saved")


def boot(vm, args, reboot=False):
    scenario = args.scenario
    mode = args.mode
    vm.expect("UEFI menu")
    # Default USB must work hands-free, including the menu timeout.
    if mode != "usb":
        vm.key({"safe": "2", "ram": "3"}[mode])
        vm.key("ret")
    vm.expect("requested=" + mode)
    if scenario == "early-removal":
        vm.detach()
        vm.expect("STOP USB boot drive not found", "STOP USB boot drive changed")
        return
    if scenario == "duplicate":
        vm.expect("STOP ambiguous boot drive")
        return
    if scenario == "low-memory":
        vm.expect("RAM short")
        mode = "usb"
    if mode == "ram":
        vm.expect("RAM image attached")
    vm.expect("checking host")
    if scenario == "corrupt-root":
        vm.expect("STOP host integrity check failed")
        return
    vm.expect("verified mapping attached")
    vm.expect("verified host")
    vm.expect("root " + mode)
    if scenario == "corrupt-meta":
        vm.expect("invalid manifest")
        return
    vm.expect("unlock ready")
    if scenario == "wrong-passphrase":
        probe_prompt(vm)
        vm.unlock(correct=False)
        vm.expect("unlock failed")
        vm.expect("unlock ready")
    vm.unlock()
    if scenario == "corrupt-vault":
        vm.expect("unlock failed")
        vm.expect("unlock ready")
        return
    vm.expect("unlocked")

    # Network checks, console startup and bundle verification run concurrently.
    expected_bundles = {"offline": "waiting for network", "corrupt-worker": "bundles unavailable"}
    required = {"console ready", expected_bundles.get(scenario, "bundles ready")}
    if scenario in ("live", "download"):
        required.add("network ready")
    if scenario == "download":
        required.add("paused")
    if reboot:
        required.add("saved defaults loaded")
    if mode == "ram" and scenario not in expected_bundles:
        required.add("safe to remove")
    while required:
        event = vm.expect(*sorted(required | {"waiting for network"}))
        required.discard(event)
        if scenario == "download" and event == "console ready":
            # Keep the fixture out of the job queue while verifying the public tool downloads.
            vm.pause(1)
            vm.key("p")
    if scenario == "corrupt-worker":
        return
    if scenario == "save" and not reboot:
        save_defaults(vm, args)
        return
    detached = mode == "ram" and scenario != "offline"
    if detached:
        vm.detach()
    if scenario == "live":
        for number in range(1, args.jobs + 1):
            expect_runtime(vm, "slot 1 listening")
            expect_runtime(vm, "slot 1 busy")
            if number == args.jobs:
                # Stop replacements before the last job finishes. Require the
                # supervisor's acknowledgment, not just delivery of a keypress.
                vm.key("p")
                final = {"paused", "slot 1 cleaned"}
                while final:
                    final.discard(vm.expect(*sorted(final | {"waiting for network"})))
            else:
                expect_runtime(vm, "slot 1 cleaned")
        if args.hold:
            vm.pause(args.hold)
        return
    if scenario == "media-lost":
        vm.detach()
        expect_runtime(vm, "media lost")
        expect_runtime(vm, "stopped")
        return
    if scenario == "audio":
        probe_audio(vm)
    if scenario == "gamepad":
        vm.connect_gamepad()
    if detached or args.screenshot or scenario == "gamepad":
        check_dashboard(vm, args.out if args.screenshot else None, safe=mode == "safe",
                        gamepad=scenario == "gamepad")


def run(args, record, result):
    qemu = shutil.which("qemu-system-x86_64")
    require(qemu, "Install qemu-system-x86_64")
    code, variables = firmware(qemu, args.ovmf_code, args.ovmf_vars)
    with tempfile.TemporaryDirectory(prefix="runfob-") as work:
        directory = Path(work)
        result["image_sha256"], decoy_hash = prepare(args.image, directory, args.scenario)
        record("GPT copies verified")
        snapshot(code, directory / "code.fd")
        snapshot(variables, directory / "vars.fd")
        deadline = time.monotonic() + args.timeout
        for attempt in range(2 if args.scenario == "save" else 1):
            if attempt:
                verify_save(directory / "usb.raw", result["image_sha256"])
                saved_sha = digest(directory / "usb.raw")
                record("only inactive slot changed, cold booting")
            vm = Machine(directory, qemu, args, record)
            vm.deadline = deadline
            try:
                result["qemu"] = vm.start()
                if args.scenario == "live":
                    print(f"Private QMP socket {directory / 'monitor.sock'}", flush=True)
                boot(vm, args, reboot=bool(attempt))
                vm.pause(0.75)
                while vm.trace.pending:
                    vm.trace.take({"waiting for network"})
                vm.verify_decoy()
            finally:
                vm.close()
                result["decoy_unchanged"] = digest(directory / "internal.raw") == decoy_hash
                require(result["decoy_unchanged"], "Internal disk contents changed")
            if attempt:
                require(digest(directory / "usb.raw") == saved_sha, "Cold boot rewrote the saved image")
                record("cold boot preserved saved image")
        record("internal disk untouched")


def main(argv=None):
    args = arguments(argv)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    args.out.mkdir(mode=0o700, parents=True, exist_ok=True)
    require(not args.out.is_symlink() and not any(args.out.iterdir()), "--out must be empty")
    started = time.monotonic()
    result = {"mode": args.mode, "scenario": args.scenario, "memory_mib": args.memory,
              "cpus": args.cpus, "network": args.allow_network, "status": "failed"}

    def interrupt(_signum, _frame):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, interrupt)
    with (args.out / "events.jsonl").open("x") as log:
        def record(event):
            elapsed = round(time.monotonic() - started, 3)
            print(json.dumps({"seconds": elapsed, "event": event}), file=log, flush=True)
            print(f"{elapsed:8.3f}s  {event}", flush=True)

        try:
            run(args, record, result)
            result["status"] = "passed"
        except KeyboardInterrupt:
            result["status"] = "cancelled"
            return 130
        except Failure as error:
            record(str(error))
            return 1
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            record("Boot harness error " + type(error).__name__)
            return 1
        finally:
            result["elapsed_seconds"] = round(time.monotonic() - started, 3)
            with (args.out / "result.json").open("x") as report:
                json.dump(result, report, indent=2)
                report.write("\n")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Failure as error:
        sys.exit(str(error))
