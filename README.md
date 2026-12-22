<div align="center">
  <a href="https://runfob.sandwich.farm/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="assets/wordmark-dark.svg">
      <img src="assets/wordmark.svg" width="226" alt="runfob">
    </picture>
  </a>

  <p><strong>Run GitHub Actions on a spare PC. Boot from USB, unlock it, and take jobs.</strong></p>

  [Plan USB](https://runfob.sandwich.farm/#plan) · [Docs](https://runfob.sandwich.farm/docs/) · [Releases](https://github.com/sandwichfarm/runfob/releases) · [Security](docs/security.md)
</div>

[![The runfob dashboard showing two busy workers, one idle worker and live CPU, memory, network and workspace use](assets/dashboard.png)](docs/workers.md)

<p align="center"><sub>Native dashboard with example jobs · <a href="assets/live-report.png">See a real job from the boot test</a></sub></p>

## Give a spare PC a queue

Prepare the drive once on macOS, Windows or Linux. On each boot, runfob unlocks your settings, connects to GitHub and starts as many workers as the PC can support. Each worker takes one job, then the host clears its workspace before accepting another.

Use a **trusted private repository** and an **x86-64 UEFI PC** with internet access. Start with four logical CPUs and 8 GiB of RAM. The live system boots Debian 13 without installing it on the PC. Stock Secure Boot, Docker actions and service containers are unsupported.

## Make the drive

**Back up the USB first.** Setup erases the whole drive after you confirm its serial number. [Check the installer](install/README.md) and [prepare your GitHub credential](docs/connect.md) before you start.

**macOS or Linux**

```sh
curl -fsSL https://runfob.sandwich.farm/get | sh
```

**Windows x64 · PowerShell 7**

```powershell
curl.exe -fsSL https://runfob.sandwich.farm/ps | pwsh -
```

[Use wget or check the install path](docs/install.md) · [Access a private release](docs/reference.md#private-release-assets)

1. Run `runfob setup` if the wizard hasn’t opened. Choose a repository or restricted runner group. Enter the GitHub App key or token at the local prompt.
2. Pick Node.js, Python, Rust or native build tools. Preload them on the drive or download them at boot. Set a passphrase for the encrypted profile.
3. Choose the USB by model, size and serial. Review the plan, confirm the erase and wait for read-back verification.
4. Boot the spare PC from USB and enter your passphrase. Choose **Run from memory** to free up the USB once the console says it’s safe to remove. Choose **Safe graphics** for a text dashboard.

## Send the first job

Add this workflow to a private repository at `.github/workflows/check-runfob.yml`. Once a worker shows **Idle**, open **Actions → Check runfob → Run workflow**.

```yaml
name: Check runfob
on: workflow_dispatch
permissions: {}

jobs:
  check:
    runs-on: [self-hosted, Linux, X64, runfob]
    steps:
      - run: echo "Hello from runfob"
```

If several PCs share the queue, [add a label](docs/first-job.md) to target one. Review everything that can run on a worker. Workers share the host kernel, so keep untrusted pull requests off this queue.

## Find out where the time went

Press <kbd>R</kbd> for **Runs**, open a job with <kbd>Enter</kbd>, then select a step to see its CPU, memory and traffic. Press <kbd>C</kbd> to compare it with an earlier matching job. GitHub’s **Actions → Read-only** permission supplies outcomes and step timings.

[![Run history showing duration, pass rate and peak memory for each example job](assets/runs-2x.png)](assets/runs-2x.png)

[Open a step report](assets/report-2x.png) · [Compare two runs](assets/compare-2x.png) · [See the live test results](assets/live-runs.png)

Press <kbd>S</kbd> or **Start** on a gamepad to change the worker limit, pause intake or turn on sound. History stays in RAM by default. To keep summaries, enable **Keep run history on USB** and choose **Save defaults** while the drive is attached.

## Go deeper

| I want to… | Start here |
| --- | --- |
| Check a plan without connecting a drive | [CLI commands](docs/reference.md) · [Browser planner](docs/webusb.md) · [Planning API](docs/reference.md#planning-api) |
| Work out how many jobs fit | [Resource limits](docs/workers.md) · [Boot modes](docs/boot.md) |
| Manage access | [Repository credentials](docs/connect.md) · [Runner groups](docs/organization.md) · [Rotation](docs/credentials.md) |
| Recover a stalled worker | [Troubleshooting](docs/troubleshooting.md) · [Operator controls](docs/settings.md) |
| Verify the release | [Boot results and coverage](tests/verification.md) · [Signature checks](ci/README.md#verify-downloads) |
| Build and test a change | [Image builder](ci/builder.md) · [Boot tests](tests/boot/USAGE.md) · [Release process](ci/README.md) |
| Read the design decisions | [Technical review, brand and interactive mockups](review/REVIEW.md) |

<details>
<summary>Inside the repository</summary>

```text
assets/      Dashboard captures and wordmarks
ci/          Release assembly, verification and deployment
crates/      Rust setup, disk writers, supervisor and console
docs/        VitePress operator guides
install/     Shell and PowerShell installers
os/          Debian host, worker isolation and toolkit images
review/      Design site and offline snapshots
signing/     Public verification key
skills/      Read-only USB planning guide for agents
tests/       UEFI boot and hardware simulations
web/         Astro landing page and USB planner
Cargo.toml   Rust workspace and release version
```

</details>
