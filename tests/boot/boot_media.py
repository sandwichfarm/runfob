"""Private, file-backed media used by the runfob boot tests."""

import hashlib
import os
from pathlib import Path
import stat
import struct
import zlib


class Failure(Exception):
    """A safe, fixed diagnostic, suitable for a CI log."""


SECTOR = 512
MIB = 1024 * 1024
SLOT = 8 * MIB
PARTITIONS = ("RUNFOB_EFI", "RUNFOB_OS", "RUNFOB_META", "RUNFOB_VAULT")


def require(ok, message):
    if not ok:
        raise Failure(message)


def regular(path):
    """Refuse devices, FIFOs and links before opening. Recheck the opened file."""
    before = path.lstat()
    require(stat.S_ISREG(before.st_mode), "Expected an ordinary file, not a link or device")
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        actual = os.fstat(fd)
        require(stat.S_ISREG(actual.st_mode) and os.path.samestat(before, actual),
                "Input changed during open")
        return os.fdopen(fd, "rb")
    except BaseException:
        os.close(fd)
        raise


def snapshot(source, target):
    """QEMU sees only this private, sparse copy. Hash all bytes, including holes."""
    hasher = hashlib.sha256()
    empty = bytes(MIB)
    with regular(source) as src, target.open("xb") as dest:
        initial = os.fstat(src.fileno())
        for chunk in iter(lambda: src.read(MIB), b""):
            hasher.update(chunk)
            if chunk == empty:
                dest.seek(MIB, os.SEEK_CUR)
            else:
                dest.write(chunk)
        final = os.fstat(src.fileno())
        require(dest.tell() == initial.st_size and initial.st_mtime_ns == final.st_mtime_ns,
                "Input changed during snapshot")
        dest.truncate()
    return hasher.hexdigest()


def digest(path):
    h = hashlib.sha256()
    with regular(path) as src:
        for chunk in iter(lambda: src.read(MIB), b""):
            h.update(chunk)
    return h.hexdigest()


def firmware(qemu, code, variables):
    """Always use a matching firmware pair. Each VM gets its own variable store."""
    if code or variables:
        require(code and variables, "Set both --ovmf-code and --ovmf-vars")
        return code, variables
    paths = [Path("/usr/share/OVMF"), Path("/usr/share/edk2/ovmf"),
             Path(qemu).resolve().parents[1] / "share" / "qemu", Path("/usr/share/qemu")]
    names = [("OVMF_CODE_4M.fd", "OVMF_VARS_4M.fd"),
             ("OVMF_CODE.fd", "OVMF_VARS.fd"),
             ("edk2-x86_64-code.fd", "edk2-i386-vars.fd")]
    for directory in paths:
        for a, b in names:
            if (directory / a).is_file() and (directory / b).is_file():
                return (directory / a).resolve(), (directory / b).resolve()
    raise Failure("No UEFI firmware pair found. Set --ovmf-code and --ovmf-vars")


def gpt_copy(disk, current, other):
    """Read only the bounded GPT layout emitted by the setup CLI."""
    disk.seek(current * SECTOR)
    header = bytearray(disk.read(SECTOR))
    require(len(header) == SECTOR and header[:8] == b"EFI PART", "Missing GPT signature")
    length, checksum = struct.unpack_from("<II", header, 12)
    header[16:20] = bytes(4)
    require(92 <= length <= SECTOR and zlib.crc32(header[:length]) == checksum,
            "Damaged GPT header")
    here, backup, first, last = struct.unpack_from("<4Q", header, 24)
    require((here, backup) == (current, other) and 34 <= first <= last < max(current, other),
            "Wrong GPT geometry")
    entries, count, stride, crc = struct.unpack_from("<QIII", header, 72)
    require((count, stride) == (128, 128), "Unexpected GPT dimensions")
    require((current == 1 and 2 <= entries and entries + 32 <= first)
            or (current != 1 and last < entries and entries + 32 <= current),
            "GPT entries overlap data")
    disk.seek(entries * SECTOR)
    table = disk.read(count * stride)
    require(len(table) == count * stride and zlib.crc32(table) == crc, "Damaged GPT entries")
    return first, last, header[56:72], table


def partitions(disk):
    size = disk.seek(0, os.SEEK_END)
    require(size >= 68 * SECTOR and size % SECTOR == 0, "Invalid disk length")
    end = size // SECTOR - 1
    primary = gpt_copy(disk, 1, end)
    require(gpt_copy(disk, end, 1) == primary, "GPT copies disagree")
    first, last, _, table = primary
    found = {}
    for offset in range(0, len(table), 128):
        entry = table[offset:offset + 128]
        if entry[:16] == bytes(16):
            continue
        start, stop = struct.unpack_from("<QQ", entry, 32)
        name = entry[56:128].decode("utf-16-le", "replace").rstrip("\0")
        require(first <= start <= stop <= last and name and name not in found,
                "Overlapping or invalid runfob partition")
        found[name] = (start * SECTOR, (stop - start + 1) * SECTOR)
        first = stop + 1
    require(tuple(found)[:4] == PARTITIONS, "Missing runfob partition or incorrect order")
    return found


def flip(disk, address):
    disk.seek(address)
    original = disk.read(1)
    require(len(original) == 1, "Missing byte for corruption test")
    disk.seek(address)
    disk.write(bytes([original[0] ^ 1]))


def verify_save(image, original_sha):
    """Prove that only the originally blank slot changed. The reboot verifies decryption."""
    with regular(image) as disk:
        start, size = partitions(disk)["RUNFOB_VAULT"]
        require(size == 2 * SLOT, "Unexpected vault size")
        offset = start + SLOT
        disk.seek(offset)
        saved = disk.read(SLOT)
        generation, length = struct.unpack_from("<QI", saved, 8)
        require(saved[1:8] == b"RUNFOB1" and generation == 2 and 0 < length <= SLOT - SECTOR
                and saved[SECTOR:].startswith(b"age-encryption.org/v1\n"), "Expected new encrypted slot")
        disk.seek(0)
        restored = hashlib.sha256()
        while disk.tell() < offset:
            block = disk.read(min(offset - disk.tell(), MIB))
            require(block, "Truncated saved image")
            restored.update(block)
        restored.update(bytes(SLOT))
        disk.seek(offset + SLOT)
        for block in iter(lambda: disk.read(MIB), b""):
            restored.update(block)
        require(restored.hexdigest() == original_sha, "Save changed bytes outside the inactive slot")


def prepare(source, directory, scenario):
    """All mutable files are created exclusively under a private temporary directory."""
    image = directory / "usb.raw"
    identity = snapshot(source, image)
    with image.open("r+b") as disk:
        parts = partitions(disk)
        if scenario == "offline":
            require("RUNFOB_WORKER" not in parts, "Use a download-at-boot image for offline tests")
        if scenario == "download":
            require(tuple(parts) == PARTITIONS, "Network download test requires a base-only USB")
        if scenario == "save":
            start, size = parts["RUNFOB_VAULT"]
            disk.seek(start + SLOT)
            require(size == 2 * SLOT and disk.read(SLOT) == bytes(SLOT), "Save needs a fresh test profile")
        if scenario == "corrupt-worker":
            require("RUNFOB_WORKER" in parts, "Worker test requires a preloaded image")
            flip(disk, parts["RUNFOB_WORKER"][0])
        if scenario == "corrupt-root":
            start, _ = parts["RUNFOB_OS"]
            flip(disk, start)
        if scenario == "corrupt-meta":
            start, size = parts["RUNFOB_META"]
            disk.seek(start)
            length, = struct.unpack("<I", disk.read(4))
            require(0 < length <= size - 68, "Unexpected manifest length")
            flip(disk, start + 4 + length)
        if scenario == "corrupt-vault":
            start, size = parts["RUNFOB_VAULT"]
            require(size == 2 * SLOT, "Unexpected vault size")
            changed = 0
            for slot in (start, start + SLOT):
                disk.seek(slot + 16)
                length, = struct.unpack("<I", disk.read(4))
                if length:
                    require(length <= SLOT - SECTOR, "Unexpected encrypted profile length")
                    flip(disk, slot + SECTOR + length - 1)
                    changed += 1
            require(changed, "Expected at least one populated slot")
        if scenario == "duplicate":
            # A second USB needs only the matching GUIDs. No second vault is needed.
            with (directory / "clone.raw").open("xb") as clone:
                size = disk.seek(0, os.SEEK_END)
                clone.truncate(size)
                for pos in (0, size - 33 * SECTOR):
                    disk.seek(pos)
                    clone.seek(pos)
                    clone.write(disk.read(34 * SECTOR if pos == 0 else 33 * SECTOR))
    # Writable, non-bootable internal SATA disk. Detect writes even outside the guards
    # by comparing the digest of the *entire* disk after qemu has stopped.
    decoy = directory / "internal.raw"
    with decoy.open("xb") as stream:
        stream.write(os.urandom(256))
        stream.seek(32 * MIB - SECTOR)
        stream.write(os.urandom(SECTOR))
    return identity, digest(decoy)
