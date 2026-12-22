---
name: runfob-plan
description: Help someone plan a runfob USB for GitHub Actions on a spare PC. Match reviewed jobs to toolkits, delivery mode and worker limits, then return a local CLI preview.
---

# Plan a runfob USB

Identify the setup computer and the PC that will boot the drive. The setup CLI runs on macOS, Linux or Windows x64. The live PC needs x86-64 UEFI, internet access and firmware that allows unsigned EFI files.

Check the workflow before recommending a plan. Only reviewed private jobs belong on these workers. Docker actions, containers, services, privileged tasks and untrusted pull requests need a different environment.

## Choose a plan

- Match the commands in the workflow to `node`, `python`, `rust` and `native`. Select `none` for a shell job that needs no toolkit. Check the [release-specific versions](https://runfob.sandwich.farm/docs/reference.md) for compatibility.
- Prefer `preload` for repeated boots or slow downloads. Choose `download` to reduce USB space and fetch the worker and selected tools into memory at each boot. Running the live system from RAM is a separate boot choice.
- Use `auto` for the worker limit unless the operator wants a lower ceiling. A CLI limit from 1 to 16 caps concurrency. Available RAM, CPU and workspace still determine admission.

Return the selected tools, tradeoffs, and an editable `runfob plan` command. For example, `runfob plan --tools node,python --delivery preload --workers auto` checks a plan offline. For exact byte counts, use the website’s `plan_runfob_usb` tool where available or add `--release-dir` with a local signed release matching the CLI.

To compare configurations without a browser, fetch the [public plans](https://runfob.sandwich.farm/api/v1/plans.json) once and filter locally. Match the exact set of tools, delivery and worker ceiling. Report the release version alongside the byte counts. If a size is `null`, report it as unknown. Review any suggested setup command with the operator before use.

## Hand off to the operator

Planning needs no credential or attached disk. Never collect a token, private key, passphrase or Wi-Fi password in chat. The operator enters those in [local setup](https://runfob.sandwich.farm/docs/prepare.md). Explain that confirming a disk write erases the entire selected USB. A plan alone grants no permission to write a drive.

For the first test, suggest a unique worker label and a [manual private job](https://runfob.sandwich.farm/docs/first-job.md).
