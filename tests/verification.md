# How we tested runfob 0.1.0

**22 December 2026** · [Signed release](https://github.com/sandwichfarm/runfob/releases/tag/v0.1.0) · [Verification commands](../ci/README.md#verify-downloads) · [Raw results](evidence/v0.1.0/)

All 24 UEFI test cases passed in QEMU. The Linux writer prepared a virtual USB drive, verified the data and ejected it. The resulting drive booted in all three modes. A separate development image completed two real GitHub Actions jobs.

**Hardware coverage** is limited to virtual USB storage, firmware and peripherals. No physical stick was erased. The tests do not establish compatibility with a particular PC, physical Wi-Fi chipset, gamepad or sound card. Stock Secure Boot is unsupported.

## What booted

The [release](https://github.com/sandwichfarm/runfob/tree/v0.1.0) contains 52 assets. The publisher downloaded and verified each one. The [boot record](evidence/v0.1.0/boot.json) identifies the release commit, digests of both signed indexes, the input image for each test, QEMU version, memory, recorded events and result. A new encrypted profile gives each prepared drive a different hash.

| Suite | Passed | What we observed |
| --- | ---: | --- |
| Preloaded | 4 | USB, safe graphics and RAM booted. With only 2 GiB available, RAM mode mounted the USB root instead. |
| Offline | 3 | All modes unlocked and showed the dashboard while waiting for the network. |
| Public download | 3 | A 528 MiB base drive fetched the worker plus Node.js, Python, Rust and native tools from GitHub without a login. The fixture paused intake. RAM mode continued after USB removal. |
| Media faults | 7 | The system detected corruption of the host, manifest, encrypted profile and worker. It also handled duplicate identifiers, early removal and loss of required media. |
| Controls and persistence | 4 | The console rejected a wrong passphrase, masked input, switched layouts, accepted a USB gamepad and produced sound only when enabled. Saved defaults survived a cold boot. |
| Virtual device | 3 | The written 2 GiB drive booted normally, saved settings in safe graphics and ran from RAM after ejection. |

Every case used a separate writable disk. QEMU reported zero writes and discards to that disk. Its hash stayed unchanged. The [boot harness](boot/USAGE.md) starts at UEFI and uses the keyboard to select a mode and unlock the drive.

### Inside the writer test

A Debian 13 ARM64 guest saw a removable USB target and a fixed disk. A small driver used the [device library](../crates/devices/src/lib.rs) from the release tag to call the signed Linux ARM64 setup binary’s privileged writer. The test rejected an incorrect confirmation before allowing a write. It used the disposable [boot profile](../crates/vault/examples/boot-profile.rs) with invalid credentials and preloaded all toolkits. We attached the resulting disk to a separate x86-64 VM.

[![Graphical console during the offline boot of the written drive](evidence/v0.1.0/usb.png)](evidence/v0.1.0/usb.png)

[See the safe graphics console](evidence/v0.1.0/safe.png) · [Inspect the test cases](boot/test_boot.py)

## Two jobs, two identities

The [live workflow](https://github.com/sandwichfarm/runfob/actions/runs/50934887321) ran while the repository was private. The first job checked that raw disks, the host control directory and the Docker socket were inaccessible. It wrote markers to its home, temporary directory and workspace. The second job checked that the markers were gone. Both checked that the job environment contained no registration configuration. The supervisor paused intake during the last job, cleaned the worker and stopped.

| Job | GitHub runner ID | Outcome |
| --- | ---: | --- |
| [First workspace](https://github.com/sandwichfarm/runfob/actions/runs/50934887321/job/157236212378) | 2 | Passed |
| [Clean replacement](https://github.com/sandwichfarm/runfob/actions/runs/50934887321/job/157237568863) | 3 | Passed |

This proof used a development image and a local registration relay restricted to the two test jobs. The runner listener connected directly to GitHub. The relay kept the operator’s GitHub credential outside the VM. Direct registration from the signed release with an operator’s own credential remains untested.

[Supervisor events and job IDs](evidence/v0.1.0/jobs.json) · [Run history](../assets/live-runs.png) · [Step report](../assets/live-report.png)

## Rust coverage

The [per-file report](evidence/v0.1.0/coverage.tsv) records instrumented lines, functions and regions with Rust 1.100.1 and cargo-llvm-cov 0.9.4. Linux covers the workspace. Windows and macOS cover the setup CLI and its libraries. The [coverage gate](../ci/check-rust.sh) requires zero missed lines and functions on each platform. Rust branch coverage and doctest coverage were not measured.

| Native target | Lines | Functions | Regions |
| --- | ---: | ---: | ---: |
| [Linux x86-64](https://github.com/sandwichfarm/runfob/actions/runs/50949385857/job/157284858537) | 12,200 / 12,200 | 1,256 / 1,256 | 96.24% |
| [Windows x64](https://github.com/sandwichfarm/runfob/actions/runs/50949385857/job/157284858525) | 5,782 / 5,782 | 609 / 609 | 93.64% |
| [macOS ARM64](https://github.com/sandwichfarm/runfob/actions/runs/50949385857/job/157284858591) | 5,071 / 5,071 | 567 / 567 | 93.76% |

These measurements include tests added after the release tag. The [device tests](../crates/devices/src/) use synthetic inventories and mocked system calls. A separate [fault injection experiment](evidence/v0.1.0/usb-guards.json) changed one USB safety decision at a time in disposable source copies. The original tests caught 12 of 14 changes. New assertions distinguish a drive one sector too small from a changed drive length, and a short read from a content mismatch. The revised tests caught all 14.

## Website and installers

The [public verification run](https://github.com/sandwichfarm/runfob/actions/runs/50950517066) passed on Apple silicon and Intel Macs, Linux ARM64 and x86-64, and Windows x64. Each job checked the signatures and verified the installer against the signed checksums before executing it. Each installed the CLI twice in a temporary home, checked the binary and compared all 128 [website plans](https://runfob.sandwich.farm/api/v1/plans.json) with the native CLI.

The [installation records](evidence/v0.1.0/install.json) include a second run of all three network boot cases on hosted Linux with QEMU 8.2.2. Those repeats are outside the 24 cases above. The interactive wizard, physical device permissions and OS elevation prompts still need hands-on testing.

[Live site measurements](evidence/v0.1.0/site.json) cover the [home page](https://runfob.sandwich.farm/) on mobile and desktop and the [guides](https://runfob.sandwich.farm/docs/) on mobile. Lighthouse 13.9.1 scored each page 100 in performance, accessibility, best practices, SEO and agentic browsing. These are lab results from individual runs.

[Cloudflare’s scanner](https://isitagentready.com/) returned **4 of 5, Agent-Integrated**. The public planning API needs no login. [Am I Agent Ready?](https://amiagentready.com/) returned HTTP 400 with a database schema error, so there is no score from that service.
