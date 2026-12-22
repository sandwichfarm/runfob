---
description: "Check whether your spare PC and private GitHub Actions workflow are a fit for runfob. Prepare a USB and run your first job."
keywords: "getting started quickstart requirements hardware x86-64 UEFI secure boot spare PC"
---

# Your first runner

Boot a spare PC from USB to run GitHub Actions jobs for a private repository.

<SetupPath />

## Before you begin

- **A trusted workflow.** Start with a private repository where you can add runners. Use [reviewed shell or JavaScript jobs](./security.md#which-jobs-fit). Docker actions and service containers need a different runner.
- **A USB drive you can erase.** Back it up first. Prepare the drive on macOS, Windows or Linux. The boot passphrase protects [credentials and settings](./security.md#what-the-passphrase-protects).
- **A spare PC.** Check for an Intel or AMD x86-64 CPU, UEFI USB boot, keyboard, display and network access. [Check firmware and memory](./boot.md#check-the-pc) before writing.
