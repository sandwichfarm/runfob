"""Exercise the actual initramfs shell under dash against a private sysfs fixture."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

HOST = Path(__file__).resolve().parents[1]
INIT = HOST / "initramfs"
UUID = "c3acd280-808b-49da-b2da-571d955671cc"
LABELS = ["RUNFOB_EFI", "RUNFOB_OS", "RUNFOB_META", "RUNFOB_VAULT"]
IMAGE = bytes(range(256)) * 64
DIGEST = hashlib.sha256(IMAGE).hexdigest()


def installed(name):
    exe = shutil.which(name)
    if not exe:
        raise AssertionError(f"Missing test dependency {name}")
    return exe


def executable(path, lines):
    path.write_text("#!/bin/sh\nset -eu\n" + lines + "\n")
    path.chmod(0o755)


class Boot(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.bin = self.root / "tools"
        self.block = self.root / "sys/class/block"
        self.state = self.root / "run/runfob"
        self.booted = self.root / "root"
        self.efivars = self.root / "sys/firmware/efi/efivars"
        self.efi = self.efivars / "LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
        self.events = self.root / "events"
        self.serial = self.root / "serial"
        self.ostree = self.root / "image"
        for directory in (self.bin, self.block, self.efivars, self.root / "run",
                          self.root / "proc", self.booted / "usr/lib/systemd", self.booted / "usr/bin"):
            directory.mkdir(parents=True, exist_ok=True)
        executable(self.booted / "usr/lib/systemd/systemd", "exit 1")
        executable(self.booted / "usr/bin/runfob-host", "exit 1")
        self.add_drive("sda")
        self.add_drive("sdb", bus="ata1")  # Internal decoy with cloned labels and UUID
        self.add_drive("sdc", uuid="7bd8385e-36c0-4964-96be-dc57045a52a3")
        for alias, name in (("dm-0", "unrelated"), ("dm-7", "runfob-os")):
            (self.block / alias / "dm").mkdir(parents=True)
            (self.block / alias / "dm/name").write_text(name + "\n")
        self.ostree.write_bytes(IMAGE + b"partition padding")
        self.efi.write_bytes(b"\x07\0\0\0" + (UUID.upper() + "\0").encode("utf-16le"))
        (self.root / "proc/mounts").write_text("")
        (self.root / "loop-control").touch()
        (self.root / "verity.conf").write_text(
            f"HOST_BYTES={len(IMAGE)}\nHOST_DIGEST={DIGEST}\nDATA_BLOCKS=3\n"
            f"ROOT_HASH={'3'*64}\nSALT={'f'*64}\n"
        )

        # Only the following unprivileged utilities can run. Never inherit a system
        # PATH in an emulated boot environment. All disk and mount APIs are fakes.
        for utility in ("awk", "tr", "dd", "cat", "sha256sum", "mkdir", "grep", "readlink"):
            (self.bin / utility).symlink_to(installed(utility))
        executable(self.bin / "sleep", ":")
        executable(self.bin / "udevadm", ":")
        executable(self.bin / "modprobe", ":")
        executable(self.bin / "partx", r'''
            for disk do :; done
            echo "partx $*" >>"$FIX/events"
            cat "$FIX/sys/class/block/${disk##*/}/uuid"
        ''')
        executable(self.bin / "losetup", r'''
            echo "losetup $*" >>"$FIX/events"
            test -s "$FIX/run/initramfs/runfob/ram/host"
            [ "$FAIL" != loop ] || exit 1
            echo /dev/loop9
        ''')
        executable(self.bin / "head", f'''
            echo "read $*" >>"$FIX/events"
            case "$3" in
                /dev/sda2) file="$FIX/image" ;;
                /dev/loop9) file="$FIX/run/initramfs/runfob/ram/host" ;;
                *) exit 99 ;;
            esac
            exec "{installed('head')}" "$1" "$2" "$file"
        ''')
        for cmd in ("dmsetup", "mount"):
            executable(self.bin / cmd, r'''
                echo "${0##*/} $*" >>"$FIX/events"
                case "$*" in
                    *overlay*)
                        echo "$CHANGE_SEQ" > "$FIX/sys/class/block/sda/diskseq"
                        if [ "$FAIL" = relabel ]; then
                            echo PARTNAME=CHANGED > "$FIX/sys/class/block/sda1/uevent"
                        fi ;;
                esac
                [ -z "$FAIL" ] || case "$*" in *"$FAIL"*) exit 12 ;; esac
            ''')

    def add_drive(self, name, bus="usb2", uuid=UUID):
        disk = self.root / "sys/devices/pci" / bus / "block" / name
        disk.mkdir(parents=True)
        (disk / "uuid").write_text(uuid + "\n")
        (disk / "diskseq").write_text("17\n")
        (self.block / name).symlink_to(disk)
        for nr, label in enumerate(LABELS, 1):
            node = disk / f"{name}{nr}"
            node.mkdir()
            (node / "partition").write_text(f"{nr}\n")
            (node / "uevent").write_text(f"MAJOR=8\nPARTNAME={label}\nMINOR=1\n")
            (self.block / node.name).symlink_to(node)

    def boot(self, cmdline="runfob.mode=usb", available=7 * 1024**2, seq="17", fail="", stop=None):
        (self.root / "proc/cmdline").write_text(f"boot=runfob {cmdline} quiet\n")
        (self.root / "proc/meminfo").write_text(f"MemAvailable: {available} kB\n")
        # Hard-coded system paths are rewritten only in a private, in-memory test copy.
        # Production code has no override for its trust roots or device checks.
        script = (INIT / "boot").read_text()
        replacements = {
            "export PATH=/usr/lib/runfob:/usr/sbin:/usr/bin:/sbin:/bin": "export PATH=$FIX/tools",
            "tools=/usr/lib/runfob": "tools=$FIX/tools",
            "-c /dev/loop-control": '-e "$FIX/loop-control"',
            ". /usr/lib/runfob/policy": f'. "{INIT}/policy"',
            ". /usr/lib/runfob/verity.conf": '. "$FIX/verity.conf"',
            ">/dev/console": '>>"$FIX/serial"',
            "/dev/tty1": "$FIX/absent-tty",
            "/proc/": "$FIX/proc/",
            "/sys/": "$FIX/sys/",
            "/run/": "$FIX/run/",
            '[ -b "$source_device" ]': '[ "$source_device" = /dev/sda2 ]',
            '[ ! -b "$mapping" ]': '[ "$mapping" != /dev/dm-7 ]',
        }
        for old, new in replacements.items():
            self.assertIn(old, script)
            script = script.replace(old, new)
        result = subprocess.run(
            [installed("dash"), "-s", str(self.booted)], input=script, text=True,
            env={"FIX": str(self.root), "PATH": str(self.bin), "CHANGE_SEQ": seq, "FAIL": fail, "LC_ALL": "C"},
            capture_output=True, timeout=30,
        )
        log = self.serial.read_text()
        if stop:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(f"runfob-init: STOP {stop}", log, result.stderr)
            self.assertFalse(self.state.exists())
            self.assertNotIn("root ready", log)
        else:
            self.assertEqual(result.returncode, 0, (log, result.stderr))
            self.assertIn("runfob-init: verified host", log)
            self.assertIn("root ready", log)
            self.assertLess(log.index("verified host"), log.index("root ready"))
            self.assertEqual((self.state / "host.sha256").read_text(), DIGEST + "\n")
            self.assertEqual((self.state / "diskseq").read_text(), "17\n")
            self.assertEqual((self.state / "disk").read_text(), "/dev/sda\n")
            self.assertEqual(self.state.stat().st_mode & 0o777, 0o700)
            self.assertNotIn("/dev/sdb", self.events.read_text())
        return log

    def test_usb(self):
        self.boot()
        self.assertEqual((self.state / "mode").read_text(), "usb\n")
        operations = self.events.read_text()
        self.assertNotIn("losetup", operations)
        self.assertIn("verity 1 /dev/sda2 /dev/sda2 4096 4096 3 3 sha256", operations)
        self.assertIn("-t squashfs -o ro /dev/dm-7 ", operations)
        self.assertIn("size=512M,noswap", operations)
        self.assertIn("-t overlay", operations)

    def test_safe_graphics(self):
        self.boot("runfob.mode=safe nomodeset")
        self.assertEqual((self.state / "mode").read_text(), "safe\n")

    def test_conflicting_or_missing_mode(self):
        for bad in ("", "runfob.mode=safe", "runfob.mode=usb nomodeset",
                    "runfob.mode=ram nomodeset=1", "runfob.mode=oops", "runfob.mode=ram runfob.mode=usb"):
            with self.subTest(cmdline=bad):
                self.serial.write_text("")
                self.boot(bad, stop="invalid boot mode")
                self.assertFalse(self.events.exists())

    def test_ram_uses_immutable_copy_at_exact_budget(self):
        self.boot("runfob.mode=ram", available=5 * 1024**2 + 16)
        self.assertEqual((self.state / "mode").read_text(), "ram\n")
        operations = self.events.read_text()
        self.assertIn("losetup --find --show --read-only", operations)
        self.assertIn("verity 1 /dev/loop9 /dev/loop9 4096", operations)
        self.assertEqual((self.root / "run/initramfs/runfob/ram/host").read_bytes(), IMAGE)

    def test_no_ram_copy_when_one_kib_short(self):
        log = self.boot("runfob.mode=ram", available=5 * 1024**2 + 15)
        self.assertIn("RAM short, using USB", log)
        self.assertEqual((self.state / "mode").read_text(), "usb\n")
        self.assertNotIn("losetup", self.events.read_text())

    def test_missing_loop_control(self):
        (self.root / "loop-control").unlink()
        self.boot("runfob.mode=ram", stop="missing loop control device")
        self.assertNotIn("losetup", self.events.read_text())

    def test_ram_reservation_failure(self):
        self.boot("runfob.mode=ram", fail="size=16384", stop="unable to reserve RAM")
        self.assertNotIn("losetup", self.events.read_text())

    def test_ram_attachment_failure(self):
        self.boot("runfob.mode=ram", fail="loop", stop="unable to attach in-memory host")
        self.assertNotIn("dmsetup", self.events.read_text())

    def test_corrupted_in_memory_host(self):
        self.ostree.write_bytes(IMAGE[:-1] + b"\x00")
        self.boot("runfob.mode=ram", stop="host integrity check failed")
        self.assertNotIn("dmsetup", self.events.read_text())

    def test_missing_memory_stat_falls_back(self):
        self.boot("runfob.mode=ram", available="unavailable")
        self.assertEqual((self.state / "mode").read_text(), "usb\n")

    def test_cloned_usb(self):
        self.add_drive("sdd")
        self.boot(stop="ambiguous boot drive")
        self.assertNotIn("read ", self.events.read_text())

    def test_wrong_efi(self):
        self.efi.write_bytes(b"malformed")
        self.boot(stop="missing boot partition identity")

    def test_missing_efi(self):
        self.efi.unlink()
        self.boot(stop="missing boot partition identity")

    def test_extra_efi_line(self):
        self.efi.write_bytes(self.efi.read_bytes() + "\nunexpected".encode("utf-16le"))
        self.boot(stop="missing boot partition identity")

    def test_missing_usb_does_not_fall_back_to_internal_disk(self):
        (self.block / "sda").unlink()
        self.boot(stop="USB boot drive not found")
        self.assertNotIn("/dev/sdb", self.events.read_text())

    def test_wrong_gpt_label(self):
        (self.block / "sda3/uevent").write_text("PARTNAME=RUNFOB_VAULT\n")
        self.boot(stop="unexpected partition layout")

    def test_missing_partition(self):
        (self.block / "sda4").unlink()
        self.boot(stop="unexpected partition layout")

    def test_wrong_gpt_index(self):
        (self.block / "sda4/partition").write_text("5\n")
        self.boot(stop="unexpected partition layout")

    def test_mixed_ancestry(self):
        (self.block / "sda2").unlink()
        (self.block / "sda2").symlink_to(self.block / "sdc2")
        self.boot(stop="unexpected partition layout")

    def test_read_error_and_bit_flip(self):
        for bad in (IMAGE[:-1], IMAGE[:-1] + b"\0"):
            self.ostree.write_bytes(bad)
            self.serial.write_text("")
            self.boot(stop="host integrity check failed")
            self.assertNotIn("dmsetup", self.events.read_text())

    def test_invalid_diskseq(self):
        (self.block / "sda/diskseq").write_text("17x\n")
        self.boot(stop="invalid USB generation")

    def test_reinserted_drive_before_handover(self):
        self.boot(seq="18", stop="USB boot drive changed")

    def test_relabelled_drive_before_handover(self):
        self.boot(fail="relabel", stop="USB partition layout changed")

    def test_dm_verity_failure(self):
        self.boot(fail="create runfob-os", stop="unable to activate dm-verity")

    def test_missing_dm_verity_device(self):
        (self.block / "dm-7/dm/name").unlink()
        self.boot(stop="dm-verity device unavailable")
        self.assertNotIn("-t squashfs", self.events.read_text())

    def test_duplicate_dm_verity_device(self):
        (self.block / "dm-0/dm/name").write_text("runfob-os\n")
        self.boot(stop="ambiguous dm-verity mapping")
        self.assertNotIn("-t squashfs", self.events.read_text())

    def test_overlay_failure(self):
        self.boot(fail="-t overlay", stop="volatile root mount failed")

    def test_upper_layer_failure(self):
        self.boot(fail="size=512M", stop="unable to mount volatile workspace")

    def test_squashfs_mount_failure(self):
        self.boot(fail="-t squashfs", stop="verified host mount failed")

    def test_missing_host(self):
        (self.booted / "usr/bin/runfob-host").unlink()
        self.boot(stop="missing host services")


class Metadata(unittest.TestCase):
    def test_metadata_includes_hash_of_complete_partition_files(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            version = "6.12.0+deb13-amd64"
            files = {"efi": ("efi.img", IMAGE), "host": ("host.squashfs", IMAGE * 65 + b"tree")}
            for name, data in files.values():
                (root / name).write_bytes(data)
            subprocess.run([sys.executable, str(HOST / "sidecars.py"), temp, version], check=True)
            for component, (name, data) in files.items():
                self.assertEqual(json.loads((root / (component + ".json")).read_text()), {
                    "id": component, "bytes": len(data), "version": version, "filename": name,
                    "sha256": hashlib.sha256(data).hexdigest(), "label": "",
                })


if __name__ == "__main__":
    unittest.main()
