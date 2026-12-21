# Prepare the USB once

Design the writer so a Mac with Apple silicon can prepare a drive for an x86-64 UEFI PC. List supported setup computers separately from supported boot targets.

## One command per shell

Publish native Rust binaries and generate two versioned commands from the same release manifest. Offer curl or wget for the POSIX shell and curl.exe or Invoke-WebRequest for PowerShell. Use [dist’s shell installer](https://axodotdev.github.io/cargo-dist/book/installers/shell.html) and [PowerShell installer](https://axodotdev.github.io/cargo-dist/book/installers/powershell.html) as packaging references. Keep the download unprivileged. Download to a private temporary location, check the pinned digest before execution, and install to the user’s bin directory. Launch setup by its actual path so the user can continue in the same terminal. Avoid [Invoke-Expression](https://learn.microsoft.com/en-us/powershell/scripting/learn/deep-dives/avoid-using-invoke-expression) and execution-policy bypasses.

The initial command trusts the page it came from. Offer independent verification with [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) and [gh release verify-asset](https://cli.github.com/manual/gh_release_verify-asset). The Rust binary and boot environment should carry the release public key. Verify a signed manifest with [minisign-verify](https://docs.rs/minisign-verify/latest/minisign_verify/struct.PublicKey.html) before trusting its version, sizes, URLs or hashes. Check every payload against that manifest. Reject unrecognized versions, ambiguous paths and an out-of-policy downgrade.

**Private preview.** Use authenticated [gh release download](https://cli.github.com/manual/gh_release_download) for testers. [Private release assets need read access](https://docs.github.com/en/rest/releases/assets#get-a-release-asset). A public install command needs an explicitly published distribution channel. For runtime downloads from a private build, request a separate read-only credential restricted to the distribution repository or offer only preloading. Never forward runner administration credentials to a download host. [GitHub limits individual release files to under 2 GiB](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases), so describe ordered chunks and the assembled digest for large bundles.

## Plan a USB in a browser

A standard flash drive exposes a USB mass-storage interface. [WebUSB protects that class](https://wicg.github.io/webusb/#protected-interface-class), and a [browser file picker](https://developer.mozilla.org/en-US/docs/Web/API/File_System_API) only grants access to files and directories. A web page cannot use those APIs to replace the disk's partition table, lock its volumes and verify the boot sectors. A device with a purpose-built [vendor-specific interface](https://developer.chrome.com/docs/capabilities/build-for-webusb) is a different case.

Offer an optional **Plan USB** action. Calculate sizes in the browser and let the user carry a short list of toolkits, the delivery choice and worker limit into the native wizard. Accept only known choices. Never take device paths, download URLs, secrets, shell fragments or permission to write from that plan. The native CLI independently verifies the manifest, collects private settings and asks for a specific disk.

## Make the irreversible step the last step

1. Check supported platforms and available storage, then identify the GitHub scope and verify its permissions. Collect the minimum reusable credential through a masked prompt or a file picker. A [registration token expires after one hour](https://docs.github.com/en/rest/actions/self-hosted-runners#create-a-registration-token-for-a-repository).
2. Select toolkits, preload or download, network defaults and any worker cap. Show actual download size, required USB size and RAM estimate. Confirm the unlock passphrase twice. Let the operator choose a keyboard layout at the boot prompt before decrypting anything.
3. Offer only eligible whole USB disks. Show model, capacity, serial suffix, physical connection and current volume names. Never preselect a disk. Offer an ordinary image file as a nondestructive alternative.
4. Finish downloads, verify files and test the encrypted profile round trip before requesting elevation. Show the data-loss warning and require typing a target-specific confirmation. Cancel on any identity or topology change.
5. Elevate only a narrow writer. Have it independently repeat the safety checks and compare the selected identity with the opened device. Keep the handle and locks until all written regions have been flushed, read back and checked. On interruption, report an incomplete drive and require a fresh selection before retrying. Eject after verification.

## Device checks

USB attachment alone does not distinguish a flash drive from a backup or a boot disk. Reject internal, system, boot, swap, read-only, virtual, ambiguous, spanned, unsupported and undersized devices. Reject disks backing the running installer or its source files. Detect replacement by comparing hardware identity, connection, size and logical sector geometry after elevation. Missing or conflicting evidence must prevent a write. Never open a user-supplied path with elevated privileges.

| Platform | Discovery and write boundary |
| --- | --- |
| Linux | Request explicit JSON columns from [lsblk](https://man7.org/linux/man-pages/man8/lsblk.8.html), including transport, type, serial, parent, major/minor, geometry and all mount points. Trace device-mapper, RAID, swap and mount ancestry. Unmount eligible children normally and acquire [an exclusive block-device handle](https://man7.org/linux/man-pages/man2/open.2.html). Abort on busy media. |
| macOS | Match physical whole USB media through [Disk Arbitration and IOKit](https://developer.apple.com/library/archive/documentation/DriversKernelHardware/Conceptual/DiskArbitrationProgGuide/ArbitrationBasics/ArbitrationBasics.html). Exclude internal devices and the physical stores backing the startup APFS container. Claim the target, [unmount all its volumes](https://developer.apple.com/library/archive/documentation/DriversKernelHardware/Conceptual/DiskArbitrationProgGuide/ManipulatingDisks/ManipulatingDisks.html) without forcing, check the callback and write through the matching raw device. |
| Windows | Check [MSFT_Disk](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/msft-disk) USB bus, unique ID, boot/system flags and sector size. Enumerate volume GUIDs including those without letters. Map [disk extents](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew), [lock](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume) every associated volume before [dismounting](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_dismount_volume), hold locks and use aligned I/O to the physical drive. |

## Portable profile and boot layout

Assemble a protective MBR and GPT for the target geometry with the [Rust gpt library](https://docs.rs/gpt/latest/gpt/). The [UEFI specification](https://uefi.org/specs/UEFI/2.11/05_GUID_Partition_Table_Format.html) places the backup header at the device’s last logical block. Copying a smaller fixed image to a larger disk leaves that header misplaced. Start with 512-byte logical sectors and reject unsupported geometry until the EFI filesystem and writer have been tested together.

| Region | Purpose |
| --- | --- |
| EFI system partition | Fixed bootloader, kernel and early boot environment from the release. |
| Live system | Read-only compressed OS, separate from optional toolkits. |
| Encrypted profile | A small dedicated partition with a bounded length and two alternating slots for complete age ciphertexts. No host filesystem driver or cryptsetup required. |
| Optional toolkits | Verified, read-only images identified by digest. Keep these out of the default live-system RAM copy. |

Use the [Rust age library](https://docs.rs/age/latest/age/) in passphrase mode for a versioned profile containing the GitHub credential, scope, optional Wi-Fi secrets, toolkit pins and defaults. Set a tested [encryption work factor](https://docs.rs/age/latest/age/scrypt/struct.Recipient.html) that fits the smallest supported host, and [cap the accepted cost](https://docs.rs/age/latest/age/scrypt/struct.Identity.html) at boot. Bound input length, authenticate the entire decrypted stream and validate the schema before acting. Minimize copies with [secrecy](https://docs.rs/secrecy/latest/secrecy/). Keep plaintext out of command lines, environment variables, files, crash dumps, diagnostics and worker processes. Give each worker only its own short-lived configuration. Apply live changes in memory and label them as session-only. Save new defaults by explicitly rewriting the encrypted profile.

**What unlocking protects.** The passphrase protects stored credentials and settings. The public boot files remain readable. Encrypting the profile cannot establish that the bootloader prompting for a passphrase is genuine. A verified boot chain needs a trusted firmware key and authenticated kernel, initramfs and root image. [dm-verity](https://docs.kernel.org/admin-guide/device-mapper/verity.html) also needs a trusted root hash. Until that chain has been tested, require physical custody of the drive and a trusted boot PC.

**Preload** stores selected runner and tool bundles on the USB. **Download** fetches verified bundles into volatile storage before advertising the matching worker labels. Both modes need GitHub connectivity to accept jobs. RAM boot is an independent choice. Only offer removal after the OS, profile and every required toolkit have been copied or fetched, verified and detached from USB storage. Keep the drive attached in USB mode.

## Verification gates

Exercise the same layout planner against sparse regular files on each OS. Cover swapped targets, duplicate serials, external boot disks, busy volumes, missing metadata, corrupted manifests, wrong passphrases, truncation, insufficient space, write interruption and read-back mismatch. Check both GPT copies and boot representative images under UEFI in QEMU. Require supervised disposable-media trials on each supported writer OS before claiming physical USB compatibility. A regular file cannot test device locks, OS remounts or controller behavior.
