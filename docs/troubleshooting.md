---
description: "Recover from boot, unlock, network, registration, memory, queue and cleanup problems. Check the result before resuming jobs."
keywords: "troubleshooting errors boot entry missing blank graphics failed unlock offline adapter Ethernet DNS clock TLS jobs stuck in queue GitHub refused insufficient memory cleanup"
---

# Diagnose a problem

Start with what the PC shows. If another worker is busy, pause new work and let that job finish before changing the network, restarting or removing a drive.

## No eligible USB drive in setup

Run `runfob devices`. Connect a writable USB directly, close programs using the drive and check that its capacity meets the minimum shown by setup. Drives with ambiguous identities can be excluded. If two devices share a serial suffix, disconnect the other drive and restart setup.

Choose **Refresh USB list**. Continue only when the exact device appears. Otherwise use a different drive or choose **Create a new disk image** to prepare a file instead.

## USB missing from the boot menu

Connect the drive directly before turning on the PC. Look for its UEFI entry in the one-time boot menu. Confirm the machine is an x86-64 PC and that its firmware permits booting from this USB.

If setup never finished verification, [write the USB again](./prepare.md#if-the-write-stops). A successful boot reaches the runfob menu. A firmware trust error needs a compatible image or a different approved PC.

## Blank or distorted display

Restart with **USB · safe graphics**. Check the display cable and input if the text console is also blank. When the console appears, unlock and check the worker list before sending work.

## Passphrase rejected

Check Caps Lock. The prompt starts in US layout, even if you chose a different layout in setup. [Select the right layout](./boot.md#unlock-locally) and try a wired keyboard. Avoid typing the phrase into a visible field to test it. If you cannot unlock the profile, [replace the credential and profile](./credentials.md).

## Missing adapter or offline host

Use wired Ethernet on a network that supplies an address automatically. A saved Wi-Fi password is available only after unlock. If the adapter never appears, try a supported adapter or another PC. Look for an address and route, then check whether an idle worker appears in GitHub.

If the PC has an address but GitHub is unreachable, check DNS and [outbound network access](./reference.md#network-access). A captive portal or restrictive proxy can block the runner even when the network link is up.

## Clock or certificate error

Check the PC’s date and time and whether the network permits time synchronization. Correct the clock or use a network with working time service. Keep TLS certificate checks enabled. Confirm the GitHub access check succeeds before retrying registration.

## GitHub refuses registration

Check the repository visibility, token expiration, organization approval and App installation. A successful read check can still be followed by a write refusal. Compare the [repository permission](./connect.md#choose-a-credential) or [runner group policy](./organization.md#restrict-the-group-first). After correcting access, confirm that GitHub shows a new idle worker.

## Job stuck in queue

1. Check for an idle worker. If all slots are busy, let a job finish. If registrations are paused, resume them.
2. Compare every `runs-on` label with a single eligible worker. Check the runner group allows this repository and workflow.
3. Open the job in GitHub and check for approval or concurrency restrictions. Run the [manual test](./first-job.md) to confirm routing.

## Insufficient memory

Use USB mode instead of copying images into RAM. Preload tools to avoid storing downloaded copies in memory. Reduce the worker ceiling if multiple jobs cause pressure. A host that cannot fit one worker needs a larger PC or a lighter workload. Check that the dashboard reports room for at least one slot.

## Cleanup failed

Keep the affected slot out of service. Record its runner name and the redacted status message. Let other jobs finish, power off and check for an offline entry in GitHub. [Remove only a confirmed stale registration](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/remove-runners).

Boot a verified drive and run the test workflow. If cleanup fails again, stop using that image for jobs. [Report the problem](./security.md#report-a-problem) without sharing credentials or raw logs.
