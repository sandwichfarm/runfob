# Where credentials and jobs live

The setup computer writes a signed system image and an encrypted profile. The live PC keeps the GitHub credential in a host service. A worker gets only the registration it needs for a single job.

## The path from USB to a job

| Boundary | May receive | Must keep out |
| --- | --- | --- |
| Rust setup wizard | Target scope, App key or token, optional network secret, toolkit pins, passphrase | Plaintext logs, secrets in arguments, persistent temporary profiles |
| Privileged writer | Verified image parts, encrypted profile, confirmed device identity | User-selected arbitrary paths and unnecessary GitHub authority |
| Boot environment | Device identity, verified OS and profile ciphertext | Other disks, arbitrary persistence, untrusted boot overrides |
| Host credential service | Decrypted profile, installation token, limited registration requests | Job code, raw workflow logs and general-purpose API forwarding |
| Worker supervisor | Capacity reservations, signed toolkit metadata, runner ID and a one-use launch channel | Long-lived GitHub secrets and unbounded requests from the display |
| Worker service | Its registration, checked toolkits, isolated workspace, job credentials supplied by GitHub | Other workers, internal disks, control sockets, vault, host network and Docker socket |
| Local display | Sanitized snapshots and a small set of authorized controls | Private keys, tokens and raw job output |

Prefer a small number of Rust binaries sharing typed request and state definitions. Keep privileged operations in separate processes with narrow interfaces. The console can restart without canceling a job. Bind control channels to local Unix sockets with peer checks and restrictive permissions. Worker namespaces have no path to those sockets.

## Boot sequence

1. **Select and verify.** Firmware starts the bootloader on the USB. The early boot environment identifies the boot device and mounts its immutable host image. Refuse ambiguous media or damaged data. A trusted firmware chain is a separate requirement for protection against modified boot code. [Host design](./host.md#how-boot-works)
2. **Unlock and discover.** Prompt on the local console. Decrypt the bounded profile, validate its version, then bring up the saved network. Keep the key and plaintext confined to the services that need them. Purge unlock input and exclude secrets from crash dumps.
3. **Check the runtime.** Resolve tool and runner versions from signed metadata. Check sizes before allocating memory. Verify each component before mounting it. In memory mode, detach only after every dependency is independent of the drive. Never fetch an executable from a URL supplied by a workflow.
4. **Reserve a slot.** Measure usable resources and reserve the full job budget. Create the isolated root, unique identity, temporary writable directories, cgroup and network policy. Check the effective restrictions before contacting GitHub for a registration.
5. **Register and listen.** Request a just-in-time configuration for that single slot and pass it directly to the worker launcher. Record the allocated ID. A successful registration request means the listener still needs to connect. [GitHub lifecycle](./github.md#from-an-empty-slot-to-a-finished-job)
6. **Retire and replace.** On listener exit, close the network, kill remaining processes, confirm the cgroup is empty and discard writable state. Reconcile the remote registration. Release the reservation only after a successful cleanup. Refill only when admission is open.

## Storage and recovery

**Public system files.** Use an EFI partition, an immutable Debian host, a separate read-only worker environment and optional toolkit images. Keep a signed manifest with versions, byte lengths and digests. Pin the verification key in the installer and the trusted boot environment. Handle large components as verified parts. [Provisioning layout](./media.md#portable-profile-and-boot-layout)

**Private settings.** Store credentials, network options, profile identity, labels and defaults in a standard passphrase-encrypted age document. Give the profile partition two bounded slots for power-loss-safe updates. Write the inactive copy, flush, decrypt to verify and preserve the previous valid copy. Keep the generation inside the authenticated data. A person with physical access could still restore an old complete profile. Revoke compromised credentials at GitHub.

**Temporary state.** Keep job files, listener data, tool downloads and counters in RAM. Use a random per-boot identifier and unique per-slot suffix. Track GitHub runner IDs in memory while the session lives. After an abrupt shutdown, never infer authority to delete an entry from its name alone. Defer unknown entries to GitHub cleanup or an operator. This also permits drive removal in RAM mode without a registration journal on the USB.

## Failure behavior

| Failure | Result |
| --- | --- |
| Wrong passphrase, malformed profile or invalid signature | No registration. Offer a retry or instructions to rebuild on a trusted machine. |
| No address, bad time or blocked HTTPS | Show the failing check and retry with bounded backoff. Preserve settings access. |
| Interrupted registration or API rate limit | Reconcile the existing request first. Honor GitHub's retry guidance. Avoid duplicate workers. |
| Capacity exhausted or unsafe isolation | Keep the slot closed. Explain which resource or restriction blocked it. |
| Job exit leaves processes, mounts or files behind | Mark the slot unavailable. Keep its reservation until cleanup succeeds. |
| Console crash or gamepad disconnect | Leave jobs running. Recover the terminal and accept keyboard input. |
| Failed settings save | Keep the current session running. Show that the previous saved defaults are still in effect. |

## What remains a trust decision

An encrypted profile protects stored secrets on a lost USB stick. It cannot authenticate the computer where the passphrase is typed. Shared-kernel workers also depend on a trusted host and reviewed jobs. Enforce [runner group restrictions and workflow review](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners) independently. If untrusted contributors or Docker jobs are a first-release requirement, revisit [the worker isolation design](./isolation.md#trust-boundary) before building.
