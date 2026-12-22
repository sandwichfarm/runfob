"""Nonprivileged tests. All media and QMP endpoints are private throwaways."""

from contextlib import redirect_stderr
import io
import json
import os
from pathlib import Path
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import Mock, patch
import zlib

import boot_media as media
import boot_vm
from boot_vm import Trace
from boot_media import Failure, MIB, SECTOR, SLOT
import run


def fixture(disk, worker=False):
    """Small valid GPT with harmless payloads, including two synthetic vault slots."""
    last = 22 * MIB // SECTOR - 1
    entries = bytearray(128 * 128)
    labels = media.PARTITIONS + (("RUNFOB_WORKER",) if worker else ())
    for index, name in enumerate(labels):
        start = (20 if index == 4 else index + 1) * MIB // SECTOR
        length = 2 * SLOT if index == 3 else MIB
        struct.pack_into("<16s16sQQQ72s", entries, index * 128, bytes(range(16)),
                         bytes([index + 1]) * 16, start, start + length // SECTOR - 1,
                         0, name.encode("utf-16-le"))
    with disk.open("xb") as file:
        file.truncate((last + 1) * SECTOR)
        for current, other, offset in ((1, last, 2), (last, 1, last - 32)):
            header = bytearray(SECTOR)
            struct.pack_into("<8sIIII4Q16sQIII", header, 0, b"EFI PART", 0x10000, 92, 0,
                             0, current, other, 34, last - 33, bytes(range(16)), offset,
                             128, 128, zlib.crc32(entries))
            struct.pack_into("<I", header, 16, zlib.crc32(header[:92]))
            file.seek(current * SECTOR)
            file.write(header)
            file.seek(offset * SECTOR)
            file.write(entries)
        file.seek(3 * MIB)
        file.write(struct.pack("<I", 2) + b"{}" + b"S" * 64)
        for pos in (4 * MIB, 4 * MIB + SLOT):
            file.seek(pos + 16)
            file.write(struct.pack("<I", 5))
            file.seek(pos + SECTOR)
            file.write(b"dummy")


def mock_save(image):
    payload = b"age-encryption.org/v1\n" + b"mock payload"
    with image.open("r+b") as disk:
        disk.seek(4 * MIB + SLOT)
        disk.write(b"\x01RUNFOB1" + struct.pack("<QI", 2, len(payload)))
        disk.seek(4 * MIB + SLOT + SECTOR)
        disk.write(payload)


def opts(mode="usb", scenario="boot", *extra):
    return run.arguments(["--image", "usb.img", "--mode", mode, "--scenario",
                          scenario, "--out", "evidence", *extra])


class MediaTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.directory = Path(tmp.name)
        self.disk = self.directory / "fixture.img"
        fixture(self.disk)

    def test_digest_source_preserved(self):
        sha = media.digest(self.disk)
        for case, offsets in (
            ("corrupt-root", (2 * MIB,)),
            ("corrupt-meta", (3 * MIB + 6,)),
            ("corrupt-vault", (4 * MIB + SECTOR + 4, 4 * MIB + SLOT + SECTOR + 4)),
        ):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as work:
                target = Path(work)
                identity, decoy = media.prepare(self.disk, target, case)
                self.assertEqual(identity, sha)
                self.assertEqual(media.digest(self.disk), sha)
                self.assertEqual(decoy, media.digest(target / "internal.raw"))
                with (target / "usb.raw").open("r+b") as output:
                    for offset in offsets:
                        media.flip(output, offset)
                self.assertEqual(media.digest(target / "usb.raw"), sha)

    def test_duplicate_only_copies_identity(self):
        media.prepare(self.disk, self.directory, "duplicate")
        with (self.directory / "clone.raw").open("rb") as clone:
            self.assertEqual(tuple(media.partitions(clone)), media.PARTITIONS)
            clone.seek(4 * MIB + SECTOR)
            self.assertEqual(clone.read(5), bytes(5))

    def test_download_fixture_cannot_rely_on_preloaded_worker(self):
        image = self.directory / "preloaded.img"
        fixture(image, worker=True)
        with self.assertRaisesRegex(Failure, "download-at-boot"):
            media.prepare(image, self.directory, "offline")
        with tempfile.TemporaryDirectory() as work:
            media.prepare(image, Path(work), "corrupt-worker")
            with (Path(work) / "usb.raw").open("rb") as copy:
                copy.seek(20 * MIB)
                self.assertEqual(copy.read(1), b"\x01")

    def test_save_verifies_inactive_slot_and_prevents_other_writes(self):
        with self.disk.open("r+b") as disk:
            disk.seek(4 * MIB + SLOT)
            disk.write(bytes(SLOT))
        sha = media.digest(self.disk)
        with self.assertRaisesRegex(Failure, "new encrypted slot"):
            media.verify_save(self.disk, sha)
        mock_save(self.disk)
        media.verify_save(self.disk, sha)
        with self.disk.open("r+b") as disk:
            media.flip(disk, MIB)
        with self.assertRaisesRegex(Failure, "outside"):
            media.verify_save(self.disk, sha)

    def test_bad_primary_and_backup(self):
        with self.disk.open("r+b") as image:
            for offset in (SECTOR + 12, 2 * SECTOR, 22 * MIB - SECTOR, 22 * MIB - 513):
                with self.subTest(offset=offset):
                    media.flip(image, offset)
                    with self.assertRaises(Failure):
                        media.partitions(image)
                    media.flip(image, offset)
            image.truncate(1000)
            with self.assertRaises(Failure):
                media.partitions(image)

    def test_bad_payload_bounds(self):
        for case, offset in [("corrupt-meta", 3 * MIB), ("corrupt-vault", 4 * MIB + 16)]:
            with self.subTest(case=case), tempfile.TemporaryDirectory() as work:
                with self.disk.open("r+b") as file:
                    file.seek(offset)
                    file.write(b"\xff" * 4)
                with self.assertRaises(Failure):
                    media.prepare(self.disk, Path(work), case)

    def test_refuses_links_fifos_and_devices(self):
        link = self.directory / "link"
        link.symlink_to(self.disk)
        fifo = self.directory / "pipe"
        os.mkfifo(fifo)
        for path in (link, fifo, Path(os.devnull), self.directory):
            with self.subTest(path=path), self.assertRaises(Failure):
                media.regular(path)
        with self.assertRaises(FileExistsError):
            media.snapshot(self.disk, self.disk)

    def test_device_substitution_closes_open_descriptor(self):
        with patch.object(os.path, "samestat", return_value=False), \
                patch.object(os, "close", wraps=os.close) as close:
            with self.assertRaisesRegex(Failure, "changed"):
                media.regular(self.disk)
        with self.assertRaises(OSError):
            os.fstat(close.call_args.args[0])

    def test_matching_firmware_pair(self):
        code = self.directory / "code"
        with self.assertRaises(Failure):
            media.firmware("unused", code, None)
        self.assertEqual(media.firmware("unused", code, self.disk), (code, self.disk))

    def test_discovery_uses_matching_firmware_only(self):
        qemu = self.directory / "bin" / "qemu-system-x86_64"
        firmware = self.directory.resolve() / "share" / "qemu"
        firmware.mkdir(parents=True)
        code = firmware / "edk2-x86_64-code.fd"
        variables = firmware / "edk2-i386-vars.fd"
        code.touch()
        original = Path.is_file
        with patch.object(Path, "is_file", lambda p: p.parent == firmware and original(p)):
            with self.assertRaises(Failure):
                media.firmware(qemu, None, None)
            variables.touch()
            self.assertEqual(media.firmware(qemu, None, None), (code.resolve(), variables.resolve()))


class SerialTests(unittest.TestCase):
    def test_untrusted_serial_is_never_output(self):
        seen = []
        trace = Trace(seen.append)
        data = (b"secret=supersecret\r\n" + b"\r\n".join(boot_vm.MENU) +
                b"\x1b[2J\nrunfob-init: requested=ram\n"
                b"runfob-init: RAM short, using USB (secret)\nrunfob-init: checking host\n"
                b"runfob-init: mounting verified root from /dev/dm-3\n"
                b"runfob-init: verified host\nrunfob-init: root ready mode=usb disk=/dev/sdb\n"
                b"runfob-host: unlock ready\nrunfob-host: unlock failed secret\n"
                b"runfob-host: unlocked\nrunfob-host: waiting for network\n"
                b"runfob-host: waiting for network\nrunfob-init: STOP secret\n")
        for value in data:
            trace.feed(bytes([value]))
        self.assertEqual(seen, ["UEFI menu", "requested=ram", "RAM short", "checking host",
                                "verified mapping attached", "verified host", "root usb",
                                "unlock ready", "unlocked",
                                "waiting for network", "STOP unknown boot error"])

    def test_rejects_echo_wrong_order_extra_workers_and_panics(self):
        for text in [boot_vm.PASSPHRASE, boot_vm.WRONG, "runfob \x1b[31mdemo only", "Kernel panic",
                     "runfob-host: slot 2 busy", "UEFI Interactive Shell", "Run from memory"]:
            with self.subTest(text=text):
                trace = Trace(lambda _: None)
                trace.feed(text[:6].encode())
                with self.assertRaises(Failure):
                    trace.feed(text[6:].encode() + b"\n")
        trace = Trace(lambda _: None)
        trace.feed(b"runfob-host: unlocked\nrunfob-host: unlock ready\n")
        with self.assertRaises(Failure):
            trace.take(["unlock ready"])

    def test_unlock_cannot_advance_without_submit(self):
        vm = object.__new__(boot_vm.Machine)
        vm.trace = Trace(lambda _: None)
        vm.key = lambda _: vm.trace.push("unlocked")
        with self.assertRaisesRegex(Failure, "before the passphrase"):
            vm.unlock()
        with self.assertRaisesRegex(Failure, "before keyboard input"):
            vm.unlock()

    def test_loop_diagnostic_omits_guest_paths(self):
        seen = []
        trace = Trace(seen.append)
        trace.feed(b"losetup: sensitive path: failed to find an unused loop device\n")
        trace.feed(b"losetup: sensitive path: unrecognized option\n")
        trace.feed(b"losetup: sensitive path: unknown text\n")
        self.assertEqual(seen, ["losetup no available loop device", "losetup unsupported option",
                                "losetup error"])
        self.assertFalse(trace.pending)
        trace.feed(b"runfob-init: host image copied to /dev/loop8\n")
        self.assertEqual(trace.take(["RAM image attached"]), "RAM image attached")


class Tape:
    """A serial trace paired with a deterministic screen and keyboard."""

    def __init__(self, *events):
        self.events = []
        self.trace = Trace(self.events.append)
        self.trace.pending.extend(events)
        self.keys = []
        self.unlocks = []
        self.frame_number = 0

    def expect(self, *expected):
        return self.trace.take(expected)

    def key(self, key):
        self.keys.append(key)

    def pause(self, seconds):
        pass

    def unlock(self, correct=True):
        self.unlocks.append(correct)

    def detach(self):
        self.events.append("detach")

    def frame(self):
        self.frame_number += 1
        return bytes([self.frame_number in (2, 3)]) * 300


def sequence(mode="usb"):
    copy = ["RAM image attached"] if mode == "ram" else []
    return ["UEFI menu", "requested=" + mode, *copy, "checking host",
            "verified mapping attached", "verified host", "root " + mode]


class BootTests(unittest.TestCase):
    def test_scenarios_do_not_enable_accidental_network(self):
        for scenario in run.SCENARIOS:
            if scenario == "live":
                continue
            mode = "ram" if scenario in ("low-memory", "detach") else "usb"
            args = opts(mode, scenario)
            command = boot_vm.command("qemu", args, 4)
            self.assertEqual(command[command.index("-nic") + 1], "none")
            self.assertNotIn(str(args.image), command)
            self.assertNotIn("-kernel", command)
            self.assertTrue(any("usb-storage" in arg for arg in command))
        live = boot_vm.command("qemu", opts("usb", "live", "--allow-network"), 4)
        self.assertIn("user,model=virtio-net-pci", live)
        for mode, scenario, options in [
            ("usb", "live", []), ("usb", "boot", ["--allow-network"]),
            ("usb", "live", ["--allow-network", "--screenshot"]),
            ("usb", "live", ["--allow-network", "--jobs", "0"]),
            ("usb", "boot", ["--timeout", "0"]),
            ("usb", "low-memory", []), ("ram", "media-lost", []),
            ("usb", "boot", ["--hold", "1"]), ("ram", "boot", ["--cpus", "0"]),
        ]:
            with redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                opts(mode, scenario, *options)

    def test_negative_no_unlock(self):
        for scenario, markers in [
            ("duplicate", ["STOP ambiguous boot drive"]),
            ("early-removal", ["STOP USB boot drive not found"]),
            ("corrupt-root", ["checking host", "STOP host integrity check failed"]),
            ("corrupt-meta", [*sequence()[2:], "invalid manifest"]),
        ]:
            with self.subTest(scenario=scenario):
                vm = Tape("UEFI menu", "requested=usb", *markers)
                run.boot(vm, opts("usb", scenario))
                self.assertFalse(vm.unlocks)
                self.assertFalse(vm.trace.pending)
        vm = Tape(*sequence(), "unlock ready", "unlock failed", "unlock ready")
        run.boot(vm, opts("usb", "corrupt-vault"))
        self.assertEqual(vm.unlocks, [True])
        self.assertFalse(vm.trace.pending)
        for pair in [("console ready", "bundles unavailable"),
                     ("bundles unavailable", "console ready")]:
            vm = Tape(*sequence(), "unlock ready", "unlocked", *pair)
            run.boot(vm, opts("usb", "corrupt-worker"))
            self.assertFalse(vm.trace.pending)

    def test_guest_resource_defaults(self):
        for scenario, cpus, ram in [("boot", 3, 6144), ("low-memory", 2, 2048), ("live", 4, 8192)]:
            args = opts("ram" if scenario == "low-memory" else "usb", scenario,
                        *(["--allow-network"] if scenario == "live" else []))
            self.assertEqual((args.cpus, args.memory), (cpus, ram))

    def test_fallback_requires_real_usb_root(self):
        events = ["UEFI menu", "requested=ram", "RAM short", *sequence()[2:-1]]
        for actual in ("ram", "usb"):
            vm = Tape(*events, "root " + actual, "unlock ready", "unlocked", "bundles ready",
                      "waiting for network", "console ready")
            if actual == "ram":
                with self.assertRaises(Failure):
                    run.boot(vm, opts("ram", "low-memory"))
            else:
                run.boot(vm, opts("ram", "low-memory"))
                self.assertNotIn("detach", vm.events)

    def test_ram_removal_requires_permission_and_settings(self):
        events = [*sequence("ram"), "unlock ready", "unlocked", "console ready", "bundles ready"]
        # Offline fixture never receives a registration.
        vm = Tape(*events, "slot 1 listening")
        with self.assertRaises(Failure):
            run.boot(vm, opts("ram", "detach"))
        self.assertNotIn("detach", vm.events)
        vm = Tape(*events, "safe to remove")
        vm.frame = iter([bytes(4000), b"1" * 4000, bytes(4000)]).__next__
        run.boot(vm, opts("ram", "boot"))
        self.assertEqual(vm.events, ["detach", "settings opened and closed"])
        self.assertEqual(vm.keys, ["3", "ret", "s", "esc"])

    def test_safe_retry_mask_and_layout(self):
        vm = Tape(*sequence("safe"), "unlock ready", "layout de", "layout us", "unlock failed",
                  "unlock ready", "unlocked", "bundles ready", "console ready")
        run.boot(vm, opts("safe", "wrong-passphrase"))
        self.assertEqual(vm.unlocks, [False, True])
        self.assertEqual(vm.keys[:4], ["2", "ret", "f2", "f1"])
        vm = Tape("layout de", "layout us")
        vm.frame = iter([bytes(300), b"w" * 300, b"i" * 300]).__next__
        with self.assertRaises(Failure):
            run.probe_prompt(vm)

    def test_download_without_network_and_live_order(self):
        common = [*sequence(), "unlock ready", "unlocked", "console ready"]
        vm = Tape(*common, "waiting for network")
        run.boot(vm, opts("usb", "offline"))
        self.assertEqual(vm.keys, [])
        vm = Tape(*common, "bundles ready", "media lost", "stopped")
        run.boot(vm, opts("usb", "media-lost"))
        self.assertEqual(vm.events, ["detach"])
        job = ["slot 1 listening", "slot 1 busy", "slot 1 cleaned"]
        vm = Tape(*common, "network ready", "bundles ready", *job, *job, "paused")
        run.boot(vm, opts("usb", "live", "--allow-network"))
        self.assertFalse(vm.trace.pending)
        self.assertEqual(vm.keys, ["p"])
        vm = Tape(*common, "bundles ready", "network ready", *job, "slot 1 busy")
        with self.assertRaises(Failure):
            run.boot(vm, opts("usb", "live", "--allow-network"))
        vm = Tape(*sequence("ram"), "unlock ready", "unlocked", "console ready",
                  "bundles ready", "safe to remove", "network ready", *job, "paused")
        run.boot(vm, opts("ram", "live", "--allow-network", "--jobs", "1"))
        self.assertEqual(vm.events, ["detach"])

    def test_no_static_dashboard(self):
        vm = Tape()
        vm.frame = lambda: bytes(400)
        with self.assertRaises(Failure):
            run.check_dashboard(vm, None)

    def test_decoy_rejects_discard_attempts_and_missing_counters(self):
        vm = object.__new__(boot_vm.Machine)
        counters = dict.fromkeys(boot_vm.MUTATIONS, 0)
        vm.execute = lambda _: [{"device": "internal", "stats": counters}]
        vm.verify_decoy()
        for field in boot_vm.MUTATIONS:
            counters[field] = 1
            with self.subTest(field=field), self.assertRaises(Failure):
                vm.verify_decoy()
            del counters[field]
            with self.assertRaises(Failure):
                vm.verify_decoy()
            counters[field] = 0

    def test_png(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "screen.png"
            run.write_png(path, b"P6\n2 1\n255\n" + bytes(range(6)))
            png = path.read_bytes()
            self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))
            self.assertEqual(zlib.decompress(png[png.index(b"IDAT") + 4:]), b"\0" + bytes(range(6)))
            with self.assertRaises(Failure):
                run.write_png(path, b"P6\n1 1\n255\nx")


def fake_guest(fd, behavior):
    """Imitate the public QMP protocol over real pipes. No VM or network required."""
    serial = socket.socket(fileno=fd)
    version = {"major": 1, "minor": 2, "micro": 3}
    print(json.dumps({"QMP": {"version": {"qemu": version}}}), flush=True)
    entered = ""
    settings = False
    saving = False
    downs = 0
    for line in sys.stdin:
        message = json.loads(line)
        name, args = message["execute"], message["arguments"]
        response = {}
        if name == "cont":
            Path("child.pid").write_text(str(os.getpid()))
            serial.sendall(b"confidential-debug-text\n" + b"\n".join(boot_vm.MENU) + b"\n")
            if behavior == "leak":
                serial.sendall(boot_vm.PASSPHRASE.encode() + b"\n")
            if behavior != "stall":
                serial.sendall(b"runfob-init: requested=usb\nrunfob-init: checking host\n"
                               b"runfob-init: mounting verified root from /dev/dm-0\n"
                               b"runfob-init: verified host\nrunfob-init: root ready mode=usb disk=/dev/sda\n"
                               b"runfob-host: unlock ready\n")
        elif name == "send-key":
            key = args["keys"][0]["data"]
            if key == "ret" and behavior in ("save", "rewrite") and settings:
                assert downs == 6
                settings = False
                saving = True
                entered = ""
            elif key == "ret" and saving:
                assert entered == boot_vm.PASSPHRASE
                mock_save(Path("usb.raw"))
                serial.sendall(b"runfob-host: defaults saved\n")
            elif key == "ret":
                assert entered == boot_vm.PASSPHRASE
                serial.sendall(b"runfob-host: unlocked\nrunfob-host: console ready\n"
                               b"runfob-host: bundles ready\nrunfob-host: waiting for network\n")
                if behavior in ("save", "rewrite"):
                    with Path("usb.raw").open("r+b") as disk:
                        disk.seek(4 * MIB + SLOT + 1)
                        if disk.read(7) == b"RUNFOB1":
                            serial.sendall(b"runfob-host: saved defaults loaded\n")
                            if behavior == "rewrite":
                                media.flip(disk, 4 * MIB + SLOT + SECTOR)
                if behavior == "cycle":
                    serial.sendall(b"runfob-host: network ready\nrunfob-host: slot 1 listening\n"
                                   b"runfob-host: slot 1 busy\n")
            elif key == "p" and behavior == "cycle":
                serial.sendall(b"runfob-host: paused\nrunfob-host: slot 1 cleaned\n")
            elif entered == boot_vm.PASSPHRASE:
                if key == "down":
                    downs += 1
                else:
                    settings = key == "s"
            else:
                entered += " " if key == "spc" else key
        elif name == "screendump":
            Path(args["filename"]).write_bytes(b"P6\n32 32\n255\n" + bytes([settings]) * (3 * 32 * 32))
        elif name == "device_del":
            assert args == {"id": "bootusb"}
            print('{"return":{}}', flush=True)
            time.sleep(0.05)
            print('{"event":"DEVICE_DELETED","data":{"device":"bootusb"}}', flush=True)
            serial.sendall(b"runfob-host: media lost\nrunfob-host: stopped\n")
            continue
        elif name == "query-blockstats":
            response = [{"device": "internal", "stats": dict.fromkeys(boot_vm.MUTATIONS, 0)}]
            if behavior == "decoy-write":
                Path("internal.raw").write_bytes(b"unexpected change")
        print(json.dumps({"return": response}), flush=True)


def harness_child(behavior, arguments):
    def fake_command(_exe, _opts, fd):
        return [sys.executable, str(Path(__file__).resolve()), "--guest", str(fd), behavior]

    # The mock guest does not need time to render or to release a key. Still pump
    # real QMP and serial sockets to exercise interleaving and transport timeouts.
    pause = boot_vm.Machine.pause
    with patch.object(run.shutil, "which", return_value=sys.executable), \
            patch.object(boot_vm, "command", fake_command), \
            patch.object(boot_vm.Machine, "pause", lambda vm, seconds: pause(vm, min(0.02, seconds))):
        return run.main(arguments)


class ProcessTests(unittest.TestCase):
    """The same CLI and cleanup path run for success, failure and cancellation."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.directory = Path(tmp.name)
        self.disk = self.directory / "fixture.img"
        fixture(self.disk)
        self.sha = media.digest(self.disk)
        self.fw = self.directory / "mock.fd"
        self.fw.write_bytes(b"unused")
        self.out = self.directory / "evidence"

    def launch(self, behavior, *extra):
        args = [sys.executable, str(Path(__file__).resolve()), "--harness", behavior,
                "--image", str(self.disk), "--out", str(self.out),
                "--ovmf-code", str(self.fw), "--ovmf-vars", str(self.fw), *extra]
        child = subprocess.Popen(args, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                 env=dict(os.environ, TMPDIR=str(self.directory)))
        self.addCleanup(self.reap, child)
        return child

    @staticmethod
    def reap(child):
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=10)
        child.stdout.close()

    def finish(self, child, expected):
        text = child.communicate(timeout=60)[0]
        self.assertEqual(child.returncode, expected, text)
        self.assertFalse(list(self.directory.glob("runfob-*")))
        self.assertEqual(self.sha, media.digest(self.disk))
        for data in (text, (self.out / "events.jsonl").read_bytes(), (self.out / "result.json").read_bytes()):
            self.assertNotIn(b"confidential-debug-text", data)
            self.assertNotIn(boot_vm.PASSPHRASE.encode(), data)
        return json.loads((self.out / "result.json").read_bytes())

    def test_interleaved_qmp_and_serial(self):
        result = self.finish(self.launch("ok", "--scenario", "media-lost"), 0)
        self.assertEqual(result["status"], "passed")
        self.assertEqual(result["qemu"], "1.2.3")
        self.assertEqual(result["image_sha256"], self.sha)
        self.assertTrue(result["decoy_unchanged"])

    def test_ordered_worker_sequence_on_mock_transport(self):
        # harness_child replaces the full QEMU command with a local Python fixture.
        result = self.finish(self.launch("cycle", "--scenario", "live", "--allow-network",
                                         "--jobs", "1", "--hold", "1"), 0)
        self.assertEqual(result["status"], "passed")

    def test_missing_image_never_launches_guest(self):
        result = self.finish(self.launch("ok", "--image", str(self.directory / "missing.img")), 1)
        self.assertNotIn("qemu", result)

    def test_real_entrypoint_preserves_evidence(self):
        self.out.mkdir()
        data = self.out / "result.json"
        data.write_bytes(b"existing")
        command = [sys.executable, str(Path(__file__).with_name("run.py")), "--image",
                   str(self.disk), "--out", str(self.out)]
        result = subprocess.run(command, capture_output=True, timeout=5)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"--out must be empty", result.stderr)
        self.assertEqual(data.read_bytes(), b"existing")

    def test_unresponsive_guest_is_reaped(self):
        vm = object.__new__(boot_vm.Machine)
        vm.serial = Mock()
        vm.process = Mock()
        vm.process.poll.return_value = None
        vm.process.wait.side_effect = [subprocess.TimeoutExpired("qemu", 5), 1]
        vm.close()
        vm.process.terminate.assert_called_once()
        vm.process.kill.assert_called_once()
        self.assertEqual(vm.process.wait.call_count, 2)
        vm.serial.close.assert_called_once()

    def test_screenshots_use_post_unlock_qmp_events(self):
        result = self.finish(self.launch("ok", "--screenshot"), 0)
        self.assertEqual(result["status"], "passed")
        self.assertNotEqual((self.out / "dashboard.png").read_bytes(),
                            (self.out / "settings.png").read_bytes())

    def test_save_reboots_only_the_private_snapshot(self):
        with self.disk.open("r+b") as disk:
            disk.seek(4 * MIB + SLOT)
            disk.write(bytes(SLOT))
        self.sha = media.digest(self.disk)
        result = self.finish(self.launch("save", "--scenario", "save", "--screenshot"), 0)
        self.assertEqual(result["status"], "passed")
        events = (self.out / "events.jsonl").read_text()
        self.assertEqual(events.count("UEFI menu"), 2)
        self.assertIn("saved defaults loaded", events)
        self.assertIn("cold boot preserved saved image", events)
        self.assertTrue((self.out / "save-prompt.png").is_file())

    def test_save_detects_an_unrequested_second_write(self):
        with self.disk.open("r+b") as disk:
            disk.seek(4 * MIB + SLOT)
            disk.write(bytes(SLOT))
        self.sha = media.digest(self.disk)
        result = self.finish(self.launch("rewrite", "--scenario", "save"), 1)
        self.assertEqual(result["status"], "failed")
        self.assertIn("Cold boot rewrote", (self.out / "events.jsonl").read_text())

    def test_decoy_mutation_is_a_failure(self):
        result = self.finish(self.launch("decoy-write"), 1)
        self.assertEqual(result["status"], "failed")
        self.assertFalse(result["decoy_unchanged"])

    def test_diagnostics_never_preserve_raw_serial_or_password(self):
        self.assertEqual(self.finish(self.launch("leak"), 1)["status"], "failed")

    def test_timeout_removes_temporary_media(self):
        result = self.finish(self.launch("stall", "--timeout", "1"), 1)
        self.assertEqual(result["status"], "failed")

    def test_cancel_reaps_guest_and_removes_temporary_media(self):
        child = self.launch("stall")
        end = time.monotonic() + 10
        while time.monotonic() < end:
            path = next(self.directory.glob("runfob-*/child.pid"), None)
            if path and path.read_text().isdigit():
                guest_pid = int(path.read_text())
                break
            time.sleep(0.05)
        else:
            self.fail("Fake guest did not start")
        child.send_signal(signal.SIGTERM)
        self.assertEqual(self.finish(child, 130)["status"], "cancelled")
        with self.assertRaises(ProcessLookupError):
            os.kill(guest_pid, 0)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--guest"]:
        fake_guest(int(sys.argv[2]), sys.argv[3])
    elif sys.argv[1:2] == ["--harness"]:
        sys.exit(harness_child(sys.argv[2], sys.argv[3:]))
    else:
        unittest.main()
