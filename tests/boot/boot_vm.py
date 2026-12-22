"""Small QMP driver. Only allow-listed serial events can leave this process."""

from collections import deque
from contextlib import ExitStack
import json
import os
import platform
import re
import select
import socket
import subprocess
import time

from boot_media import Failure, require
from gamepad import Gamepad

PASSPHRASE = "runfob demo only"
WRONG = "runfob wrong only"
MENU = (b"Run from USB", b"Run from USB (safe graphics)", b"Run from memory")
MUTATIONS = (
    "wr_operations", "failed_wr_operations", "invalid_wr_operations",
    "unmap_operations", "failed_unmap_operations", "invalid_unmap_operations",
)
HOST = {
    "unlock ready", "unlock failed", "unlocked", "console ready", "bundles ready",
    "layout de", "layout us", "paused",
    "bundles unavailable", "defaults saved", "saved defaults loaded",
    "safe to remove", "media lost", "waiting for network", "network ready", "invalid manifest",
    "RAM short, using USB for bundles", "service failed", "stopped",
    "slot 1 listening", "slot 1 busy", "slot 1 cleaned",
}
STOP = {
    "host integrity check failed", "ambiguous boot drive", "USB boot drive changed",
    "USB boot drive not found", "missing boot partition identity", "invalid boot mode",
    "UEFI variables unavailable", "USB discovery incomplete", "unexpected partition layout",
    "missing host partition", "unable to reserve RAM", "unable to copy host",
    "unable to attach in-memory host", "unable to activate dm-verity",
    "dm-verity activation timed out", "verified host mount failed",
    "unable to mount volatile workspace", "volatile root mount failed", "missing host services",
    "invalid USB generation", "missing USB generation", "USB partition layout changed",
    "ambiguous dm-verity mapping", "dm-verity device unavailable",
    "loop driver unavailable", "loop control timed out", "missing loop control device",
}

# The initramfs can fail before the host service starts. Provide enough context
# to distinguish a missing helper from a missing driver without logging the line.
LOOP_ERRORS = {
    "invalid option": "unsupported option",
    "unrecognized option": "unsupported option",
    "unused loop": "no available loop device",
    "no such file": "missing path",
    "invalid argument": "invalid argument",
    "not found": "missing helper",
    "permission denied": "access denied",
    "operation not permitted": "operation denied",
    "device or resource busy": "device busy",
    "failed to set up": "attach failed",
}


def marker(line):
    """Emit constants and constrained enum values only. Never return arbitrary guest text."""
    if "Kernel panic" in line or "UEFI Interactive Shell" in line or "Error loading \\EFI" in line:
        raise Failure("Guest failed to boot")
    if "runfob-init: " in line:
        body = line.split("runfob-init: ", 1)[1]
        if body.startswith("STOP "):
            return body if body[5:] in STOP else "STOP unknown boot error"
        if body.startswith("RAM short, using USB"):
            return "RAM short"
        if re.fullmatch(r"host image copied to /dev/loop[0-9]+", body):
            return "RAM image attached"
        if re.fullmatch(r"mounting verified root from /dev/dm-[0-9]+", body):
            return "verified mapping attached"
        if body in ("checking host", "verified host"):
            return body
        for mode in ("usb", "safe", "ram"):
            if body == "requested=" + mode:
                return body
            if re.fullmatch("root ready mode=" + mode + r" disk=/dev/sd[a-z]+", body):
                return "root " + mode
    if "runfob-host: " in line:
        body = line.split("runfob-host: ", 1)[1]
        if body in HOST:
            return body
        if body.startswith("slot "):
            raise Failure("Unexpected worker number or state")
    return None


class Trace:
    def __init__(self, record):
        self.record = record
        self.pending = deque()
        self.buffer = b""
        self.menu = b""
        self.network = False

    def feed(self, chunk):
        self.buffer += chunk
        if PASSPHRASE.encode() in self.buffer or WRONG.encode() in self.buffer:
            raise Failure("The unlock input appeared on the serial console")
        if self.menu is not None:
            self.menu = (self.menu + chunk)[-16384:]
        if self.menu is not None and MENU[-1] in self.menu:
            start = 0
            for title in MENU:
                position = self.menu.find(title, start)
                require(position >= 0, "Missing or reordered boot menu choices")
                start = position + len(title)
            self.menu = None
            self.push("UEFI menu")
        # systemd-boot paints the menu using cursor movement, without a newline.
        lines = self.buffer.split(b"\n")
        self.buffer = lines.pop()[-16384:]
        for raw in lines:
            line = re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", raw).decode("ascii", "replace")
            require(PASSPHRASE not in line and WRONG not in line,
                    "The unlock input appeared on the serial console")
            if "losetup:" in line:
                reason = next((msg for hint, msg in LOOP_ERRORS.items() if hint in line.lower()), "error")
                self.record("losetup " + reason)
            event = marker(line.strip())
            if event == "waiting for network":
                if self.network:
                    continue
                self.network = True
            if event:
                self.push(event)

    def push(self, event):
        require(len(self.pending) < 128, "Unexpected volume of status events")
        self.record(event)
        self.pending.append(event)

    def take(self, expected):
        value = self.pending.popleft()
        require(value in expected, f"Expected {' or '.join(sorted(expected))}, got {value}")
        return value


def command(qemu, options, serial_fd):
    accel = options.accel
    if accel == "auto":
        native = platform.machine().lower() in {"x86_64", "amd64"}
        accel = "kvm:tcg" if native and os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg"
    args = [
        qemu, "-machine", "q35,accel=" + accel, "-cpu", "host" if accel == "kvm" else "max",
        "-nodefaults", "-no-reboot", "-no-shutdown", "-display", "none", "-device", "VGA",
        "-m", str(options.memory), "-smp", str(options.cpus),
        "-drive", "if=pflash,unit=0,format=raw,readonly=on,file=code.fd",
        "-drive", "if=pflash,unit=1,format=raw,file=vars.fd",
        "-device", "qemu-xhci,id=xhci",
        "-drive", "if=none,id=stick,format=raw,file=usb.raw",
        "-device", "usb-storage,bus=xhci.0,id=bootusb,drive=stick,serial=RUNFOBTEST,bootindex=1,removable=on",
        "-drive", "if=none,id=internal,format=raw,file=internal.raw",
        "-device", "ide-hd,drive=internal,bus=ide.0,serial=KEEPINTACT",
        "-chardev", "socket,id=s0,fd=" + str(serial_fd), "-serial", "chardev:s0",
        "-qmp", "stdio", "-S",
    ]
    if options.scenario == "duplicate":
        args += ["-drive", "if=none,id=copy,format=raw,file=clone.raw",
                 "-device", "usb-storage,bus=xhci.0,id=copyusb,drive=copy,serial=CLONEDTEST"]
    if options.scenario == "audio":
        args += ["-audiodev", "wav,id=cue,path=cue.wav,out.frequency=48000,out.format=s16,out.channels=2",
                 "-device", "ich9-intel-hda", "-device", "hda-output,audiodev=cue"]
    if options.scenario in ("live", "download") and options.allow_network:
        args += ["-nic", "user,model=virtio-net-pci"]
        if options.scenario == "live":
            args += ["-qmp", "unix:monitor.sock,server=on,wait=off"]
    else:
        args += ["-nic", "none"]
    return args


class Machine:
    def __init__(self, directory, qemu, options, record):
        self.directory = directory
        self.trace = Trace(record)
        self.deadline = time.monotonic() + options.timeout
        self.messages = deque()
        self.qmp = b""
        self.removed = False
        self.pad = None
        with ExitStack() as hosts, ExitStack() as guests:
            self.serial, guest = socket.socketpair()
            hosts.enter_context(self.serial)
            guests.enter_context(guest)
            args = command(qemu, options, guest.fileno())
            fds = [guest.fileno()]
            if options.scenario == "gamepad":
                controller, port = socket.socketpair()
                hosts.enter_context(controller)
                guests.enter_context(port)
                self.pad = Gamepad(controller)
                fds.append(port.fileno())
                args += ["-chardev", f"socket,id=pad,fd={port.fileno()}",
                         "-device", "usb-redir,bus=xhci.0,chardev=pad,streams=off"]
            self.process = subprocess.Popen(
                args, cwd=directory,
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                pass_fds=tuple(fds), start_new_session=True,
                env={"PATH": os.defpath, "HOME": str(directory), "TMPDIR": str(directory), "LC_ALL": "C"},
            )
            hosts.pop_all()  # Machine.close owns the host sockets after Popen succeeds

    def start(self):
        greeting = self.reply()
        require("QMP" in greeting, "Missing QMP greeting")
        self.execute("qmp_capabilities")
        self.execute("cont")
        version = greeting["QMP"]["version"]["qemu"]
        return ".".join(str(int(version[k])) for k in ("major", "minor", "micro"))

    def close(self):
        try:
            if self.process.poll() is None:
                self.process.terminate()
                try:
                    self.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait(timeout=5)
        finally:
            self.process.stdout.close()
            self.process.stdin.close()
            self.serial.close()
            if self.pad:
                self.pad.stream.close()

    def pump(self, deadline, reason):
        left = min(self.deadline, deadline) - time.monotonic()
        require(left > 0, "Timed out waiting for " + reason)
        streams = [self.serial, self.process.stdout]
        if self.pad:
            streams.append(self.pad.stream)
        for stream in select.select(streams, [], [], min(left, 1))[0]:
            data = os.read(stream.fileno(), 65536)
            require(data, "QEMU exited while waiting for " + reason)
            if stream == self.serial:
                self.trace.feed(data)
                continue
            if self.pad and stream == self.pad.stream:
                self.pad.feed(data)
                continue
            frames = (self.qmp + data).split(b"\n")
            self.qmp = frames.pop()
            for frame in frames:
                message = json.loads(frame)
                if (message.get("event") == "DEVICE_DELETED"
                        and message.get("data", {}).get("device") == "bootusb"):
                    self.removed = True
                elif "event" not in message:
                    self.messages.append(message)

    def reply(self):
        deadline = time.monotonic() + 30
        while not self.messages:
            self.pump(deadline, "QMP response")
        return self.messages.popleft()

    def execute(self, name, **kwargs):
        request = {"execute": name, "arguments": kwargs}
        self.process.stdin.write(json.dumps(request).encode() + b"\n")
        self.process.stdin.flush()
        message = self.reply()
        require("return" in message, "QMP command failed: " + name)
        return message["return"]

    def expect(self, *expected):
        while not self.trace.pending:
            self.pump(self.deadline, " or ".join(expected))
        return self.trace.take(expected)

    def pause(self, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            self.pump(deadline, "guest response")

    def key(self, code):
        self.execute("send-key", keys=[{"type": "qcode", "data": code}], **{"hold-time": 45})
        self.pause(0.13)

    def connect_gamepad(self):
        deadline = time.monotonic() + 30
        while not self.pad.connected:
            self.pump(deadline, "usbredir greeting")
        self.pad.attach()
        self.trace.record("USB gamepad attached")
        while not self.pad.receiving:
            self.pump(deadline, "HID interrupt polling")
        self.pad.report()
        self.trace.record("USB gamepad polling")

    def button(self, name):
        self.pad.report(name)
        self.pause(0.25)
        self.pad.report()

    def unlock(self, correct=True):
        # The only accepted input is this pair of public fixture strings.
        require(not self.trace.pending, "Host advanced before keyboard input")
        for char in PASSPHRASE if correct else WRONG:
            self.key("spc" if char == " " else char)
        require(not self.trace.pending, "Host advanced before the passphrase was submitted")
        self.key("ret")

    def detach(self):
        self.execute("device_del", id="bootusb")
        deadline = time.monotonic() + 15
        while not self.removed:
            self.pump(deadline, "USB removal")
        self.trace.record("QMP USB detached")

    def verify_decoy(self):
        stats = self.execute("query-blockstats")
        device = next((x for x in stats if x.get("device") == "internal"), None)
        # A failed request or a discard of already empty space need not change
        # the final digest. Require explicit zero counters for those too.
        require(device and all(device["stats"].get(op) == 0 for op in MUTATIONS),
                "Could not verify an untouched internal disk")

    def frame(self):
        path = self.directory / "frame.ppm"
        self.execute("screendump", filename=path.name)
        data = path.read_bytes()
        path.unlink()
        require(data.startswith(b"P6\n"), "Expected QEMU PPM screenshot")
        return data
