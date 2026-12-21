# What would prove a release works?

Start with a blank virtual USB stick. Have the shipped installer write it, boot it through UEFI, enter one passphrase and watch two consecutive jobs finish on distinct workers. The second job must find no files from the first. Keep the image digest, test results and cleaned boot transcript together so the evidence identifies exactly what shipped.

These are proposed acceptance tests. No product build has run yet.

## What “full coverage” means

1. Every supported requirement has a named test, the platform it ran on and a recorded outcome. A missing, ignored or skipped required case blocks the corresponding support claim. List hardware results separately.
2. Target zero uncovered executable lines in first-party Rust on each applicable platform. Run `cargo llvm-cov --workspace --locked --fail-under-lines 100 --show-missing-lines` and retain per-file reports. Exercise platform-specific code natively. Record every exclusion and report region, function and branch data separately. [Rust coverage instrumentation](https://doc.rust-lang.org/rustc/instrument-coverage.html) measures what compiled. [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) still treats branch and doctest coverage as unstable. A line count alone cannot show whether a refusal actually prevented a write.
3. Exercise both outcomes of every safety decision. Inject short writes, failed flushes, network failures, races and corrupted fixtures. Prove each fail-closed assertion by changing the relevant decision in a test build and confirming the test fails. Check scripts, OS configuration and browser flows with behavioral tests.

## Required checks

| Area | Pass condition |
| --- | --- |
| Installer and setup | Test the documented one-liners on clean macOS, Windows and Linux hosts for every shipped architecture. Verify version and digest, retry installation, cancel before confirmation and reject modified downloads. A failed install preserves the existing binary. |
| Device safety | Replay native device inventories covering the system disk, an external boot disk, ambiguous ancestry, a too-small stick, removal and device substitution after confirmation. Every refusal produces zero writes. A successful image passes full read-back, and flipping one byte fails verification. |
| Encryption | Two writes with the same fixture secrets produce different ciphertext. Neither the output nor logs, arguments or temporary files contain the plaintext marker. Wrong passphrases and modified ciphertext fail before registration. A correct unlock works after a reboot. |
| Boot | Test USB, safe graphics and RAM against both preload and download policies. Prove the selected mode from the actual mounts, flags and process state. Test insufficient RAM before copying, offline startup, damaged packs, recovery, and a second attached disk whose contents remain unchanged. |
| Workers | Inject denied access, rate limiting, clock skew, a network outage, a hung listener, a failed job and a crash during cleanup. Bound retries, respect capacity limits, finish busy work when lowering the limit, and never reuse a dirty workspace. Verify a worker cannot read the provisioning credential, a sibling's files or raw disks. |
| Console | Replay all navigation with keys and a controller. Check focus, resize, a small display, sound off, missing audio and disconnected input. Verify CPU, RAM and network values against known telemetry samples, including counter resets. |
| Web and docs | Build both sites. Check internal links, redirects, copy and paste of installer commands, keyboard navigation, narrow and wide layouts, metadata and crawlability. Record the agent-readiness checker, URL, date and actual result when deployed. |

Use unprivileged file-backed device fixtures on pull requests. Exercise native block-device access on disposable lab hardware with an explicitly designated test stick. Require an initial physical write and cold boot per advertised hardware combination, and repeat affected tests after storage, kernel, firmware, graphics or input changes. Record the tested hardware matrix. Generic CI cannot validate every USB bridge, physical gamepad or firmware implementation.

## Boot the release image

Run QEMU on Linux with [OVMF read-only firmware and a fresh writable variable store](https://sources.debian.org/src/edk2/2022.11-6%2Bdeb12u2/debian/ovmf.README.Debian). Attach the actual installer output as [xHCI USB mass storage](https://www.qemu.org/docs/master/system/devices/usb.html). Direct kernel boot would skip the part the PC must discover. Use [QMP](https://www.qemu.org/docs/master/interop/qemu-qmp-ref.html) for menu selections, test-only keystrokes, network transitions and screenshots. Assert ordered events within a timeout. Capture only redacted diagnostics.

Select [TCG software emulation](https://www.qemu.org/docs/master/about/emulation.html) when KVM is unavailable. GitHub [does not guarantee nested virtualization](https://docs.github.com/en/actions/concepts/runners/github-hosted-runners). A [standard private Linux runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) has 2 CPUs, 8 GB RAM and 14 GB disk. Split image building from VM tests, stream compressed artifacts and use a larger isolated builder when the measured footprint exceeds that budget. If workers need KVM, run that integration on a KVM-capable host.

## Separate simulation from live GitHub proof

On pull requests, use a local HTTP fixture and a fake listener. Never give these jobs release secrets or access to personal devices. Keep default workflow permissions read-only, pin actions to full commit SHAs and avoid executing pull request code in privileged contexts. [GitHub Actions security guidance](https://docs.github.com/en/actions/reference/security/secure-use)

For a trusted release candidate, use a dedicated private test repository and a narrowly scoped installation token. Give the candidate a unique label and a capacity of one. Dispatch two sequential, secret-free test jobs. Match both [workflow job records](https://docs.github.com/en/rest/actions/workflow-jobs) to the expected runner IDs, verify each identity disappears after its job and check that job two cannot find job one's marker. On timeout, cancel pending test jobs and remove only the [registrations created by the test](https://docs.github.com/en/rest/actions/self-hosted-runners). Without credentials, mark live verification **unrun**. GitHub's [ephemeral runner contract](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#ephemeral-runners-for-autoscaling) covers one job per registration. The appliance must separately prove local cleanup.

## Automated delivery

Plan for a private repository on GitHub Free. [Deployment environments and environment secrets](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) are unavailable for this combination. Keep the release job restricted to trusted changes on the default branch. Separate publishing from pull request builds. Use a dedicated signer with narrowly scoped access. Any repository secret is only as safe as the people and code that can change its workflows.

1. On a reviewed version change on the default branch, run the checks against that exact commit. Build the installer matrix, boot image and optional packs once. Record software versions, licenses, bill of materials, byte lengths and SHA-256 digests. Test the identical bytes that will ship.
2. In a separate trusted job, sign the versioned manifest with a protected signing key, for example via [Minisign](https://jedisct1.github.io/minisign/). Verify against a separately trusted public key before writing a device or running a pack. Test missing signatures, stale versions and corrupted parts. Private GitHub [build attestations](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) require Enterprise Cloud.
3. Grant release-write permission only to the publisher. Create a draft with its tag fixed to the tested commit, upload the complete asset set, download and verify it, then publish. Use [immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases) where enabled. Keep each [asset under 2 GiB](https://docs.github.com/en/repositories/releasing-projects-on-github/about-releases), splitting large images into numbered parts with per-part and whole-image digests. A retry must refuse to replace a published version.
4. Call deployment as a dependent job or reusable workflow. A release/tag created by [`GITHUB_TOKEN`](https://docs.github.com/en/actions/concepts/security/github_token) generally does not trigger a downstream event-based workflow. Smoke-test the deployed documentation, installer and version, and retain the prior site for rollback.

**Private preview constraint.** [Private release downloads require repository access](https://docs.github.com/en/rest/releases/assets#get-a-release-asset). An anonymous curl command cannot fetch private GitHub assets directly. Support authenticated setup using [GitHub CLI](https://cli.github.com/manual/gh_release_download) or a read-only release credential. Keep this credential separate from runner registration. For a public one-liner with private source, distribute only the approved binaries and signed manifest through a public release channel. Runtime downloads must also have a working source after reboot. Test them with an empty cache and no setup-machine login.
