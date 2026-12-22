## Boot an x86-64 PC from USB

[Install the setup CLI](https://runfob.sandwich.farm/docs/install.html) on macOS, Linux or Windows. Choose your private GitHub repository and toolkits, then prepare a spare USB drive. **Writing the drive erases it.** Boot it on a trusted UEFI PC and unlock your encrypted profile.

Use **Runs** to inspect completed jobs and **Settings** to control workers, pause intake or keep encrypted summaries. In memory mode, wait for the removal signal before unplugging the drive.

### Compatibility

- Intel or AMD PC with UEFI USB boot, keyboard, display and internet access. Start with four logical CPUs and 8 GiB of RAM.
- The boot files require firmware that permits unsigned EFI binaries. Stock Secure Boot is unsupported.
- Use reviewed shell and JavaScript jobs in private repositories. Workers share a kernel. Docker actions, service containers and untrusted code are outside this release.
- The passphrase protects credentials and settings. The boot files and toolkits are readable. Keep custody of the drive.

The test matrix uses file-backed QEMU USB drives, virtual firmware and simulated peripherals. No physical PC, USB bridge or supported-device list is certified. See [testing](https://github.com/sandwichfarm/runfob/blob/main/tests/boot/USAGE.md) and [security](https://runfob.sandwich.farm/docs/security.html).

### Downloads

Use the installer or choose the `runfob-*` executable matching the **setup computer**. Standalone EFI and SquashFS files are individual parts of the image. Let the CLI verify, combine and write them.

The Ed25519 signatures authenticate `release.json` and `SHA256SUMS`. For manual verification, obtain the trusted public key independently and follow the [verification instructions](https://github.com/sandwichfarm/runfob/blob/main/ci/README.md#verify-downloads). The release also includes component inventories, license notices and source archives.
