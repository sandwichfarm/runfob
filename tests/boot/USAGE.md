# Boot a disposable test drive

Run the protocol and media tests with Python 3.9 or later on Linux or macOS. These tests use private temporary files and a local QMP fixture. They need no VM, credentials or administrator access.

```sh
python3 -m unittest discover -s tests/boot -p 'test_*.py' -v
```

For a real boot, install [qemu-system-x86](https://packages.debian.org/trixie/qemu-system-x86) and [ovmf](https://packages.debian.org/trixie/ovmf) on Debian or Ubuntu. On macOS, install [Homebrew QEMU](https://formulae.brew.sh/formula/qemu). The harness searches the QEMU installation for matching firmware. To select custom firmware, supply both `--ovmf-code` and `--ovmf-vars`. Use matching, uncompressed raw firmware files. KVM is selected when accessible on Linux. Use `--accel tcg` for [software emulation](https://www.qemu.org/docs/master/about/emulation.html), including on Apple silicon.

## Test a preloaded image

Create a raw, file-backed runfob image with the public test passphrase `runfob demo only` and disposable settings. Never use a personal profile. The harness accepts no passphrase argument. The supplied path must be a regular file. It refuses physical devices and symlinks.

```sh
python3 tests/boot/run.py --image fixture.img --mode usb --screenshot --out .work/usb
python3 tests/boot/run.py --image fixture.img --mode safe --out .work/safe
python3 tests/boot/run.py --image fixture.img --mode ram --out .work/ram
```

Each output directory must be new or empty. Every invocation checks both GPT copies, makes a private snapshot, and starts UEFI with a fresh variable store, an [emulated USB stick](https://www.qemu.org/docs/master/system/devices/usb.html) and a writable SATA decoy. QEMU receives no network interface by default. USB mode tests the automatic countdown. Safe graphics and RAM mode select the menu entry with [QMP](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html). The initramfs checks the safe graphics kernel flags before reporting its mode.

| Scenario | Expected evidence |
| --- | --- |
| `boot` | Host verification, correct final root, local unlock, dashboard and verified bundles. In RAM mode the harness waits for removal permission, detaches USB and opens and closes Settings. |
| `detach` | Explicit alias for the RAM boot test. Requires `--mode ram`. |
| `offline` | With a download-at-boot image, unlock succeeds and the dashboard stays available while waiting for the network. |
| `download` | A base-only image fetches its worker and selected tools from the public release. The harness requires an active network, a confirmed pause and verified bundles. Requires `--allow-network`. |
| `low-memory` | With `--mode ram`, a 2048 MiB guest reports the shortage and mounts the USB root instead. |
| `wrong-passphrase` | Switch to German and back to US, compare the masks for different equal-length strings, reject an incorrect passphrase and retry successfully. |
| `corrupt-root` | A changed host image fails integrity verification before unlock. |
| `corrupt-meta` | A changed manifest signature is rejected before unlock. |
| `corrupt-vault` | A changed final byte in each populated ciphertext prevents unlock. |
| `corrupt-worker` | A damaged preloaded worker bundle prevents the host from admitting work. |
| `duplicate` | A second USB with the same partition identifiers stops boot. |
| `early-removal` | Removing the stick during discovery stops boot. |
| `media-lost` | Removing required media after USB or safe boot reports media loss and stops the supervisor. |
| `save` | Start with a fresh preloaded profile in USB or safe mode. Toggle sound, open Save, authenticate again and check that only the second slot changed. Cold-boot the snapshot and confirm the new generation decrypts without rewriting the USB. |
| `audio` | Start with sound off. Enable sound, navigate Settings and check for audible PCM on the emulated output. Mute and repeat the same navigation, checking for silence. |
| `gamepad` | After keyboard unlock, attach a virtual USB HID gamepad and wait for interrupt polling. Use Start to open Settings and B to return to the dashboard. |

Use `--scenario` to choose a row. A timeout, premature exit, unexpected marker, serial passphrase echo, decoy write or changed decoy digest fails the test. The default VM time limit is 900 seconds. USB and safe mode default to 6144 MiB and three CPUs. RAM mode and offline downloads use 8192 MiB. Live tests default to 8192 MiB and four CPUs. The low-memory test uses 2048 MiB and two CPUs. Use `--timeout`, `--memory` in MiB and `--cpus` to adjust the guest. Ctrl+C or SIGTERM stops QEMU and removes temporary media.

The audio test uses an output-only Intel HDA codec and the [QEMU WAV backend](https://www.qemu.org/docs/master/system/invocation.html). Its scratch recording is deleted with the VM. The controller test needs a QEMU build that lists `usb-redir` in `qemu-system-x86_64 -device help`. Debian trixie provides it. Some macOS builds omit it. The fixture implements the [USB redirection protocol](https://github.com/SPICEorg/usbredir/blob/master/usb-redirection-protocol.txt) on a private socket pair. Neither test opens host audio or input devices.

## Read the evidence

`events.jsonl` contains elapsed seconds and allow-listed status events. The guest's raw serial stream is never written to disk. `result.json` records the source image SHA-256, boot request, resource settings, networking state, QEMU version, decoy integrity and outcome. `--screenshot` saves `dashboard.png`, `settings.png` and `restored.png` only after a successful offline unlock. Save tests also capture the empty save prompt. Review screenshots before sharing them. They may include fixture metadata.

The [QEMU block counters](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html) must show zero writes and discards on the decoy, including failed and invalid requests. The harness also hashes the entire decoy after stopping QEMU.

The dashboard check samples the color palette to distinguish the text console in safe mode from antialiased graphics in USB and RAM modes. It looks for pixels that change when Settings opens and return when it closes. This heuristic cannot assess typography or physical display compatibility. Check real hardware separately.

## Verify public downloads

Run this check on a published release. Use the disposable `boot-profile` fixture with invalid credentials. This test permits outbound HTTPS and never needs GitHub account access.

```sh
cargo build --locked --release --example boot-profile -p runfob-vault
bash ci/boot.sh download ./runfob target/release/examples/boot-profile release .work/public-boot
```

The `release` directory must contain the signed `release.json`, its `release.json.sig`, `efi.img` and `host.squashfs`. The script builds a fresh image and requests all four toolkits at boot. It tests USB, safe graphics and RAM in turn. In RAM mode it also detaches the stick and opens Settings. Network tests disable screenshots. The separate `all` suite runs all 18 offline cases and leaves networking off.

## Observe a live worker

Use an isolated private test repository and single-worker fixture with dedicated, short-lived test authority. Keep the public test passphrase out of production. Do not retain, publish or cache an image containing usable credentials.

Use `--scenario live` with `--allow-network` to test registration and actual jobs. Keep this command out of untrusted pull request jobs.

```sh
python3 tests/boot/run.py --image private-test.img --mode usb \
  --scenario live --allow-network --jobs 2 --timeout 3600 --out .work/live
```

Tail `events.jsonl` to watch the guest. Dispatch one job at a time to the fixture's unique label. The harness requires an ordered listening, busy and cleaned cycle per job. It presses P when the final job starts and waits for the supervisor to confirm the pause and finish cleaning up. It never uses the GitHub API itself. Match the two [GitHub job records](https://docs.github.com/en/rest/actions/workflow-jobs) to different runner IDs, check the second workspace for residue and reconcile only registrations belonging to the test. The serial events alone cannot prove these results.

A live run prints a private UNIX QMP socket path. It grants control over the VM. Never publish or forward it. Use `--hold SECONDS` for inspection after the expected jobs, within the total timeout. Live screenshots are disabled. Revoke test authority and remove the source fixture after the trial.
