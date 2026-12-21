# Prepare once. Unlock at boot.

A developer with a spare PC should be able to lend it to a private GitHub Actions queue without installing an operating system on the PC. After setup, the usual interaction is choosing the USB drive in the firmware boot menu and entering its passphrase.

## Before the first boot

The setup machine runs macOS, Windows or Linux. The proposed first boot target is an Intel or AMD x86-64 PC with UEFI, USB boot, a keyboard, a usable display and a supported network adapter. Secure Boot compatibility depends on firmware trust. Check it before writing. The installer will never change the PC's firmware settings.

A working network, a trusted GitHub workflow and permission to add a runner are prerequisites. Anyone who can influence a job can execute code on its worker. Start with reviewed private repositories and restricted organization groups. Jobs that need Docker, service containers, privileged operations or unreviewed fork code are outside this first profile. [See the isolation tradeoffs](./isolation.md).

## Create the drive

1. **Install the Rust CLI.** Copy the command for the current shell. Install into a user-owned location. The command should lead straight into setup when a terminal is available. Print the exact command to resume otherwise. Keep disk-writing privileges out of the installer.
2. **Check the machine.** Detect the operating system, CPU architecture, network access, space to stage downloads and eligible USB devices. Let the user explore options or make a disk image without inserting a stick.
3. **Choose who can send jobs.** Enter a repository or organization and, for an organization, a runner group. Show the matching [GitHub permission](./github.md#what-goes-on-the-drive). Accept a dedicated App key or a scoped, expiring token. Check access before downloading large files. A read check cannot guarantee a successful write. Reserve actual registration for the live host.
4. **Pick the environment.** Start with Git, shell tools, certificates and the GitHub runner. Offer searchable, versioned toolkits for Node.js, Python, Rust and native builds. Show installed and transfer sizes, included libraries, matching labels and limits. Select **Preload** to put the chosen bundles on the USB or **Download at boot** to fetch them into RAM. Display the extra credentials needed for private downloads.
5. **Choose defaults.** Use wired DHCP and automatic capacity unless changed. Offer saved Wi-Fi, keyboard layout, custom labels, a worker ceiling and sound. Confirm the boot passphrase twice using the selected layout. Losing the passphrase requires revoking the credentials and preparing a new profile.
6. **Select the disk last.** Show model, connection, capacity, serial suffix and current volumes. No default selection. Show a review with editable choices and a warning that all data on that device will be lost. Require a confirmation specific to that disk. [Recheck identity after elevation](./media.md#device-checks).
7. **Write, verify and eject.** Confirm every download and the encrypted profile round trip before the first destructive write. Keep progress visible through read-back. If verification fails, label the drive incomplete and explain how to start over.

## Boot and connect

| Choice | What the operator can expect |
| --- | --- |
| USB · default | Boot after a short timeout. Keep the drive attached. Keep temporary job files in RAM. |
| USB · safe graphics | Use a basic console when the graphical dashboard is unusable. Keep the same controls and job policy. |
| Memory | Check capacity, copy the required images, verify them and detach the drive. Wait for explicit permission on screen before unplugging. Offer USB mode if memory falls short. |

Unlock the encrypted profile locally. Discover CPU affinity, memory, available workspace, network links, addresses, default route, display, input devices and audio. Load saved Wi-Fi only after unlocking. Check DNS, clock, TLS, download access and GitHub separately. On a working network the first worker appears without another prompt.

A failed check should name the problem and offer an action. For example, an expired GitHub token should lead to credential rotation. A missing Wi-Fi driver should identify the adapter and offer Ethernet. A disconnected machine should keep the console available and retry with backoff.

## Operate without a shell

The home screen shows how many workers are idle, busy or draining, why capacity is limited, and whether the USB must stay attached. Show CPU load, available memory and network rates with units. Open a worker to see elapsed time, job identity when available, resource use and the last safe status message.

| Setting | When it takes effect |
| --- | --- |
| Sound, display density, reduced motion | Immediately. Default to muted. Every audible cue has a visual equivalent. |
| Worker ceiling, pause or resume | Stop excess registrations first. Preserve active jobs. Show the requested and effective counts until they agree. |
| Labels and active toolkits | Verify availability and apply to new workers. Drain old registrations with the previous labels. |
| Network | Warn before disconnecting active jobs. Keep a way back to the last working connection. |
| Saved defaults and credentials | Apply ordinary changes to the current session. Explicitly save defaults to an attached, writable profile after reauthentication. Use setup for credential replacement. |

Use the keyboard or a gamepad to move focus, open details, go back and enter settings. Use a keyboard for secrets. [Input mappings and display fallback](./interface.md) apply even after the graphical process restarts.

## Shut down cleanly

Choose **Drain and power off** to stop replacements, finish active jobs, retire remaining listeners and remove their writable files. Show progress and flag any registration the host could not reconcile. Put an immediate stop behind a separate confirmation explaining that jobs may be canceled. Losing power can leave an offline entry at GitHub. [Reconcile only known registrations](./github.md#from-an-empty-slot-to-a-finished-job) on the next boot.
