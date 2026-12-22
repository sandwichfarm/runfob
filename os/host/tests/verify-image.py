#!/usr/bin/python3 -I
"""Check an assembled, trusted CI build as an unprivileged user on Debian 13."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import pefile  # Debian's systemd-ukify dependency


def require(condition, detail):
    if not condition:
        raise ValueError(detail)


def read(*args):
    return subprocess.check_output(args)


def settings(path):
    return dict(line.split("=", 1) for line in path.read_text().splitlines())


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_manifest(directory, record):
    subprocess.run(["sha256sum", "--check", "--strict", "host.SHA256SUMS"], cwd=directory, check=True)
    for component, file in (("efi", "efi.img"), ("host", "host.squashfs")):
        path = directory / file
        actual = json.loads((directory / f"{component}.json").read_text())
        require(actual == {
            "id": component, "filename": file, "version": record["kernel"],
            "sha256": digest(path), "bytes": path.stat().st_size, "label": "",
        }, f"invalid {component} release sidecar")
        require(0 < actual["bytes"] < 2**31, "release asset outside GitHub size limit")
        if component == "host":
            require(record["HOST_DIGEST"] == actual["sha256"], "expected host digest differs")
            require(int(record["HOST_BYTES"]) == actual["bytes"], "expected host size differs")


def check_host(path, record):
    # Verify the appended tree at its actual byte offset, without opening a device mapper.
    blocks = int(record["DATA_BLOCKS"])
    subprocess.run([
        "veritysetup", "--no-superblock", "--hash", "sha256", "--salt", record["SALT"],
        "--data-blocks", str(blocks), "--data-block-size", "4096", "--hash-block-size", "4096",
        "--hash-offset", str(4096 * blocks), "verify", path, path, record["ROOT_HASH"],
    ], check=True)

    def cat(member):
        return read("unsquashfs", "-cat", path, member)

    require(not cat("etc/fstab").strip(), "persistent mount configuration")
    require(not cat("etc/machine-id").strip(), "shared machine ID")
    users = {u[0]: u for u in (line.split(":") for line in cat("etc/passwd").decode().splitlines())}
    for n in range(1, 17):
        user = users[f"runfob{n}"]
        require(user[2:4] == [str(61000 + n)] * 2, "wrong slot user or group")
        require(user[-1] == "/usr/sbin/nologin", "slot user has a login shell")
    for user in ("runfob-broker", "runfob-console"):
        require(users[user][2] != "0" and users[user][-1] == "/usr/sbin/nologin", "privileged control user")
    require(users["runfob-broker"][3] != users["runfob-console"][3], "broker shares the console group")
    for layout in ("us", "de", "hu"):
        require(cat(f"usr/share/keymaps/{layout}.map").strip(), "empty keymap")
    for font in ("IBM-Plex", "Space-Grotesk"):
        require(b"OPEN FONT LICENSE" in cat(f"usr/share/doc/runfob-console/{font}-OFL.txt"), "missing OFL")
    for name in ("host", "console"):
        require(cat(f"usr/bin/runfob-{name}").startswith(b"\x7fELF"), "wrong executable format")
        require(f"ExecStart=/usr/bin/runfob-{name}\n".encode() in
                cat(f"etc/systemd/system/runfob-{name}.service"), "wrong service entrypoint")
    require(cat("usr/lib/runfob/slot").startswith(b"#!"), "missing slot executable")
    require(cat("usr/lib/runfob/worker.py").strip(), "missing worker launcher")


def check_efi(path, record, temp):
    def get(member):
        return read("mcopy", "-i", path, "::/" + member, "-")

    require(get("EFI/BOOT/BOOTX64.EFI").startswith(b"MZ"), "missing removable-media bootloader")
    loader = get("loader/loader.conf").decode().splitlines()
    for line in ("default runfob-usb.conf", "timeout 4", "editor no", "auto-entries no"):
        require(line in loader, f"invalid loader option {line}")

    common = {}
    for number, mode in enumerate(("usb", "safe", "ram"), 1):
        entry = get(f"loader/entries/runfob-{mode}.conf").decode().splitlines()
        require(f"sort-key runfob-{number}" in entry, "incorrect menu position")
        require(f"efi /EFI/runfob/{mode}.efi" in entry, "incorrect menu target")
        image = pefile.PE(data=get(f"EFI/runfob/{mode}.efi"), fast_load=True)
        require(image.FILE_HEADER.Machine == 0x8664, "expected EFI x86-64 image")
        sections = {s.Name.rstrip(b"\0").decode(): s.get_data()[:s.Misc_VirtualSize] for s in image.sections}
        cmdline = sections[".cmdline"].rstrip(b"\0").decode().split()
        for arg in ("boot=runfob", f"runfob.mode={mode}", "noresume", "panic=0",
                    "systemd.gpt_auto=0", "rd.systemd.gpt_auto=0", "systemd.getty_auto=no"):
            require(arg in cmdline, f"{mode} missing {arg}")
        require(("nomodeset" in cmdline) == (mode == "safe"), f"{mode} has incorrect graphics flags")
        for key in (".linux", ".initrd"):
            signature = hashlib.sha256(sections[key]).hexdigest()
            require(common.setdefault(key, signature) == signature, f"{key} differs between boot modes")
        if number == 1:
            (temp / "initrd").write_bytes(sections[".initrd"])
        image.close()

    subprocess.run(["unmkinitramfs", temp / "initrd", temp / "unpacked"], check=True)
    for cpu in ("GenuineIntel", "AuthenticAMD"):
        files = list((temp / "unpacked").glob(f"**/kernel/x86/microcode/{cpu}.bin"))
        require(len(files) == 1 and files[0].stat().st_size > 0, f"missing {cpu} CPU update archive")
    files = list((temp / "unpacked").glob("**/usr/lib/runfob/verity.conf"))
    require(len(files) == 1, "no unique embedded verity configuration")
    config = settings(files[0])
    for key in ("HOST_BYTES", "DATA_BLOCKS", "HOST_DIGEST", "ROOT_HASH", "SALT"):
        require(config[key] == record[key], f"{key} differs from EFI image")
    programs = files[0].parent
    require((programs / "boot").is_file() and (programs / "policy").is_file(), "missing boot scripts")
    for program in ("partx", "losetup", "dmsetup", "sha256sum", "head"):
        binary = programs / program
        require(not binary.is_symlink() and binary.read_bytes().startswith(b"\x7fELF"),
                f"missing standalone initramfs executable {program}")
    modules = (programs.parents[2] / "conf/modules").read_text().split()
    for driver in ("loop", "dm_verity", "squashfs", "overlay", "usb_storage", "uas"):
        require(driver in modules, f"missing early module request for {driver}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("Usage: os/host/tests/verify-image.py BUILD_OUTPUT")
    # Debian installs veritysetup in sbin, outside a typical unprivileged PATH.
    os.environ["PATH"] = "/usr/sbin:/usr/bin:/sbin:/bin"
    folder = Path(sys.argv[1]).resolve()
    metadata = settings(folder / "host.build.txt")
    check_manifest(folder, metadata)
    check_host(folder / "host.squashfs", metadata)
    with tempfile.TemporaryDirectory() as work:
        check_efi(folder / "efi.img", metadata, Path(work))
    print("Verified host integrity tree, services, keymaps, all three UKIs and embedded boot metadata.")
