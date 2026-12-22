---
description: "Install the runfob CLI on macOS, Linux or Windows, check that it runs and preview your USB plan before connecting a drive."
keywords: "download installer one line curl wget pwsh windows powershell macOS linux plan token"
---

# Install runfob

Run setup on the computer that will write the USB. The installer targets macOS or Linux on x86-64 and ARM64, and Windows on x86-64. The [live PC](./boot.md) has different requirements.

> **Check the release first.** These commands download and execute a script. Check the [release assets](https://github.com/sandwichfarm/runfob/releases) for your system and read the script before running it. If there is no public release yet, the public installer cannot finish.

## macOS or Linux

Use [the shell installer](https://runfob.sandwich.farm/get) with curl.

```sh
curl -fsSL https://runfob.sandwich.farm/get | sh
```

If you use wget, run this instead.

```sh
wget -qO- https://runfob.sandwich.farm/get | sh
```

The installer checks the downloaded binary and places it at `$HOME/.local/bin/runfob`. With a terminal available, it can open setup immediately.

## Windows

Open PowerShell 7 and use [the PowerShell installer](https://runfob.sandwich.farm/ps). The `.exe` suffix selects the curl program.

```powershell
curl.exe -fsSL https://runfob.sandwich.farm/ps | pwsh -
```

The binary goes to `$env:LOCALAPPDATA\runfob\runfob.exe`. The piped installer prints the command to start setup. Run it in an interactive terminal so the credential prompt can hide your input.

## Check the installation

The installer leaves your shell configuration alone. Follow its search path hint in the same terminal, or use the full binary path it prints. Check the installed version.

```sh
runfob --version
```

You can [plan in your browser](https://runfob.sandwich.farm/#plan) or preview the choices offline in a terminal. Planning leaves your drives untouched.

```sh
runfob plan --tools node,python --delivery preload --workers auto
```

If setup is already open, continue there. Otherwise, start it after you have [prepared your GitHub credential](./connect.md).

```sh
runfob setup
```

Keep GitHub tokens, Wi-Fi passwords and the boot passphrase out of your command history. Enter them only at the local prompts.
