# A live host for a spare PC

**Choose Debian 13 stable (Trixie), amd64, UEFI.** Build the operating system once on Linux. The Rust setup program on macOS, Windows or Linux writes verified components and a locally encrypted profile to the selected USB drive. The target PC needs a compatible USB boot path. Preparing the drive on an Apple silicon Mac does not make that Mac a supported boot target.

## Why Debian

[GitHub lists Debian 10+ and Ubuntu 20.04+ for the Linux runner](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#supported-operating-systems). [Debian 13](https://www.debian.org/releases/) supplies a supported base for both the host and the disposable worker environment. This lets us keep one package manifest family, one security feed and one integration test matrix.

| Candidate | What it offers | Decision |
| --- | --- | --- |
| Debian 13 | [Minimal root trees and SquashFS output](https://manpages.debian.org/trixie/mmdebstrap/mmdebstrap.1.en.html), [live image tooling](https://live-team.pages.debian.net/live-manual/html/live-manual/overview-of-tools.en.html) and no desktop requirement | Use separate host and worker roots. The host can stay small when a developer adds a compiler. |
| Ubuntu LTS | GitHub-supported userland and [Casper live overlays](https://manpages.ubuntu.com/manpages/noble/man7/casper.7.html) | Strong second choice for workloads tied to Ubuntu packages. Casper also needs safeguards around media discovery and copying to memory. |
| Alpine | [Small base built around musl and BusyBox](https://alpinelinux.org/about/) | Plausible host for a separate Debian guest. A second distribution would add maintenance, and Alpine lacks GitHub's listed native runner support. |
| NixOS | [Declarative configuration and custom installation media](https://nixos.org/manual/nixos/stable/) | Useful for a team already maintaining Nix packages. Running GitHub's binaries directly on it is outside the listed OS matrix. |

These are engineering tradeoffs. There are no measured claims here about boot time, RAM consumption or image size.

## How boot works

1. **Find this drive.** Use [systemd-boot](https://manpages.debian.org/trixie/systemd-boot/systemd-boot.7.en.html) on the EFI System Partition. A [multi-profile unified kernel image](https://manpages.debian.org/trixie/systemd-ukify/ukify.1.en.html) can share one kernel and initial RAM disk across three menu choices. Default to USB after a short timeout. Disable the boot menu editor.
2. **Check the operating system before asking for a passphrase.** A small [initramfs hook](https://manpages.debian.org/trixie/initramfs-tools-core/initramfs-tools.7.en.html) resolves the boot partition's [LoaderDevicePartUUID](https://manpages.debian.org/trixie/systemd-boot/sd-stub.7.en.html) and accepts only matching partitions on that physical device. Reject missing or ambiguous identity. Bind the read-only SquashFS root to a [dm-verity root hash](https://docs.kernel.org/admin-guide/device-mapper/verity.html) embedded in the kernel image. Check worker images and tools against a signed manifest before mounting.
3. **Keep writes temporary.** Mount a bounded [tmpfs](https://docs.kernel.org/filesystems/tmpfs.html) upper layer over the immutable root using [OverlayFS](https://docs.kernel.org/filesystems/overlayfs.html). Disable disk swap, [automatic GPT mounts](https://manpages.debian.org/trixie/systemd/systemd-gpt-auto-generator.8.en.html) and general persistence. Never use an internal SSD for workspace or spillover.
4. **Unlock locally.** Keep only the selected profile, credentials and intentional settings changes in the encrypted vault. The boot files, OS and public tool packs are readable. The job receives neither the vault nor the authority to register other runners.

| Boot menu | Behavior |
| --- | --- |
| Run from USB | Read compressed blocks on demand. Leave the stick connected. |
| Run from USB · Safe graphics | Add [`nomodeset`](https://docs.kernel.org/admin-guide/kernel-parameters.html) and use the Linux text console. This depends on firmware providing a usable display. |
| Run from memory | Check available memory against actual compressed host, worker and selected pack sizes plus system headroom and at least one job budget. Check again after unlock when the pack list is known. If short, explain the deficit and offer USB mode. Only show “Safe to remove” once all files are copied and verified and every device mount, loop, mapper and open handle is released. Changes made after removal belong to this session. |

[Debian's stock live-boot options](https://manpages.debian.org/trixie/live-boot-doc/live-boot.7.en.html) explain the custom hook. A missing `live-media=DEVICE` can trigger broader disk discovery, and `toram` attempts to copy the whole read-only medium. Neither behavior establishes which disk the operator trusts or how much space jobs need.

**Boot trust has a limit.** Encrypting the profile protects a lost drive at rest. A replaced bootloader could still capture the passphrase. Claim Secure Boot support only for a tested, firmware-trusted loader and [signed kernel image with embedded command line and initrd](https://manpages.debian.org/trixie/systemd-boot/sd-stub.7.en.html). A release signature alone does not establish that chain. Until then, require trusted hardware and media and make any firmware limitations visible before writing the USB.

## What goes in the base

Include the Debian kernel, USB storage and input modules, Ethernet and Wi-Fi drivers, selected [redistributable firmware](https://www.debian.org/releases/stable/amd64/ch02s02.en.html), CA roots, time synchronization, NetworkManager, the local console and the supervisor. Omit a desktop, SSH daemon, installer, automount service and host Docker socket. Leave [machine identity empty at build time](https://manpages.debian.org/trixie/systemd/machine-id.5.en.html).

Use [automatic wired networking](https://manpages.debian.org/trixie/network-manager/NetworkManager.conf.5.en.html). Load saved Wi-Fi settings only after unlock into [root-only runtime profiles](https://manpages.debian.org/trixie/network-manager/nm-settings-keyfile.5.en.html). Check address, DNS, clock and GitHub HTTPS separately. Report missing firmware or blocked connectivity before attempting registration. Preloading toolchains saves downloads. A job still needs GitHub connectivity.

## Rebuild and recovery

Pin the Linux builder, [Debian and security archive snapshots](https://snapshot.debian.org/), packages, runner and tool digests. Normalize [SquashFS timestamps](https://manpages.debian.org/trixie/squashfs-tools/mksquashfs.1.en.html). Compare two clean builds of unsigned payloads before claiming reproducibility. Exclude randomized per-device identifiers and encrypted user data from that comparison.

Refresh security inputs in CI and publish verified component images, keeping [each GitHub release asset below 2 GiB](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases#storage-and-bandwidth-quotas). Updating a prepared stick should preserve the encrypted profile through an explicitly verified backup and restore path. Keep a last-known-good compatible release available. A stale runner may still be [ineligible for jobs](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#runner-software-updates-on-self-hosted-runners).

Measure compressed bytes, bytes fetched, time to unlock and first idle worker, peak RAM during copying and steady idle RAM. Exercise all three modes under UEFI in QEMU with a decoy internal disk and then on real Intel and AMD machines. Test low memory, duplicate drive identities, root corruption, wrong passphrases, missing firmware and early removal. A passing virtual boot cannot establish physical hardware support.
