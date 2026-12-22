"""A single emulated USB HID gamepad on a private usbredir 0.7 socket.

Only the descriptors and requests for this fixed input device are implemented.
There is no physical USB access, network listener or forwarding.
"""

import struct

from boot_media import Failure, require

HELLO, CONNECT, RESET, INTERFACES, ENDPOINTS = 0, 1, 3, 4, 5
SET_CONFIG, GET_CONFIG, CONFIG_STATUS = 6, 7, 8
SET_ALT, GET_ALT, ALT_STATUS = 9, 10, 11
START_INPUT, STOP_INPUT, INPUT_STATUS, CANCEL = 15, 16, 17, 21
CONTROL, INPUT = 100, 103
# Device version, endpoint packet sizes, 64-bit IDs, 32-bit bulk length.
CAPABILITIES = (1 << 1) | (1 << 4) | (1 << 5) | (1 << 6)
EP = 0x81
VENDOR, PRODUCT = 0xF0B0, 1
BUTTONS = {"start": 1 << 11, "back": 1 << 1}
REPORT = bytes.fromhex(
    "05 01 09 05 a1 01 "                       # Generic desktop, gamepad
    "05 09 19 01 29 10 15 00 25 01 "          # Button usages 1 to 16
    "75 01 95 10 81 02 "                       # 16 one-bit buttons
    "05 01 09 30 09 31 15 81 25 7f "          # Signed X and Y, centered at 0
    "75 08 95 02 81 02 c0"
)
HID = bytes.fromhex("09 21 11 01 00 01 22") + struct.pack("<H", len(REPORT))
DESCRIPTORS = {
    1: struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x200, 0, 0, 0, 64, VENDOR, PRODUCT, 0x100, 0, 0, 0, 1),
    2: (bytes.fromhex("09 02 22 00 01 01 00 80 32 09 04 00 00 01 03 00 00 00")
        + HID + bytes.fromhex("07 05 81 03 08 00 08")),
    0x21: HID,
    0x22: REPORT,
}


class Gamepad:
    def __init__(self, stream):
        self.stream = stream
        self.buffer = b""
        self.connected = False
        self.receiving = False
        self.header = struct.Struct("<III")  # HELLO always has a 32-bit ID

    def send(self, kind, packet, ident=0):
        self.stream.sendall(self.header.pack(kind, len(packet), ident) + packet)

    def describe(self):
        # 16 OUT endpoints followed by 16 IN endpoints. Only EP0 and IN1 exist.
        types = bytearray([255] * 32)
        types[0] = types[16] = 0
        types[17] = 3
        intervals = bytearray(32)
        intervals[17] = 8
        sizes = [0] * 32
        sizes[0] = sizes[16] = 64
        sizes[17] = 8
        self.send(ENDPOINTS, types + intervals + bytes(32) + struct.pack("<32H", *sizes))
        self.send(INTERFACES, struct.pack("<I", 1) + bytes(32) + b"\x03" + bytes(95))

    def attach(self):
        self.describe()
        self.send(CONNECT, struct.pack("<BBBBHHH", 1, 0, 0, 0, VENDOR, PRODUCT, 0x100))

    def report(self, button=None):
        require(self.receiving, "Guest has not enabled the gamepad")
        bits = BUTTONS[button] if button else 0
        self.send(INPUT, struct.pack("<BBHHbb", EP, 0, 4, bits, 0, 0))

    def control(self, packet, ident):
        ep, request, request_type, _, value, index, limit = struct.unpack_from("<BBBBHHH", packet)
        data = None
        if request == 6 and request_type in (0x80, 0x81):
            data = DESCRIPTORS.get(value >> 8)
        elif request == 0 and request_type in (0x80, 0x81, 0x82):
            data = bytes(2)
        elif request == 1 and request_type == 0xA1:  # Get report
            data = bytes(4)
        elif request_type == 0x21 and request in (10, 11):  # Set idle / protocol
            data = b""
        status = 4 if data is None else 0  # STALL unsupported requests
        payload = (data or b"")[:limit]
        header = struct.pack("<BBBBHHH", ep, request, request_type, status, value, index, len(payload))
        self.send(CONTROL, header + payload, ident)

    def receive(self, kind, packet, ident):
        if kind == HELLO:
            caps, = struct.unpack_from("<I", packet, 64)
            require(caps & CAPABILITIES == CAPABILITIES, "QEMU lacks usbredir XHCI capabilities")
            self.send(HELLO, struct.pack("<64sI", b"runfob test gamepad", CAPABILITIES))
            self.header = struct.Struct("<IIQ")
            self.connected = True
        elif kind == CONTROL:
            self.control(packet, ident)
        elif kind in (GET_CONFIG, SET_CONFIG):
            if kind == SET_CONFIG:
                self.describe()
            self.send(CONFIG_STATUS, b"\x00\x01", ident)
        elif kind in (GET_ALT, SET_ALT):
            if kind == SET_ALT:
                self.describe()
            self.send(ALT_STATUS, bytes(3), ident)
        elif kind in (START_INPUT, STOP_INPUT):
            require(packet == bytes([EP]), "Unexpected gamepad endpoint")
            self.receiving = kind == START_INPUT
            self.send(INPUT_STATUS, bytes([0, EP]), ident)
        elif kind == RESET:
            self.receiving = False
        elif kind != CANCEL:
            raise Failure("Unexpected usbredir request")

    def feed(self, chunk):
        self.buffer += chunk
        while len(self.buffer) >= self.header.size:
            kind, length, ident = self.header.unpack_from(self.buffer)
            require(length <= 65536, "Oversized usbredir request")
            end = self.header.size + length
            if len(self.buffer) < end:
                break
            packet = self.buffer[self.header.size:end]
            self.buffer = self.buffer[end:]
            self.receive(kind, packet, ident)
