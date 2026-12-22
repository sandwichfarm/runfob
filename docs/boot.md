---
description: "Boot an x86-64 UEFI PC from a runfob USB, choose safe graphics or memory mode and know when you can remove the drive."
keywords: "boot modes safe graphics blank screen basic console text fallback memory RAM detached remove USB secure boot firmware keyboard x86-64"
---

# Boot and unlock the drive

Use the PC’s one-time UEFI boot menu. Selecting the USB for this boot lets the PC return to its usual system when you shut down and remove it.

## Check the PC

The live image targets Intel and AMD x86-64 PCs with UEFI USB boot. The computer that wrote the image can use a different architecture. You need a display, a keyboard for the passphrase and a network adapter the live system can use. Check the [release notes](https://github.com/sandwichfarm/runfob/releases) for hardware test results before relying on a particular model.

**Stock Secure Boot is unsupported.** Use a PC whose firmware policy already allows the runfob boot files. A signed download does not add those files to the firmware’s trust list. If the machine requires a different trusted boot chain, choose another approved PC.

Plan for [at least one worker](./workers.md#how-many-jobs-fit) after the operating system and tools have loaded. One slot needs at least 5 GiB available including the host reserve. Running from memory also needs room for the files copied off the USB.

## Choose a mode

1. Insert the verified USB before turning on the PC.
2. Open the firmware boot menu and select the UEFI entry for that drive.
3. Choose a mode from the runfob menu.

| Mode | When to use it |
| --- | --- |
| USB | The usual choice. The system reads from the USB during the session. Keep it plugged in. |
| USB · safe graphics | Use the text console if the dashboard is blank or distorted. Keep the drive attached. |
| Memory | Copy system files into RAM. The early memory check can fall back to USB mode if there is too little space. Check the active mode on screen. |

> **Wait for the removal signal.** Even in memory mode, keep the USB connected until the running system explicitly confirms it has detached the drive. If you see no confirmation, leave it in place until the PC powers off.

## Unlock locally

The unlock prompt starts with the US keyboard layout. Select your layout before typing. Press <kbd>F1</kbd> for US, <kbd>F2</kbd> for German or <kbd>F3</kbd> for Hungarian. Changing layouts clears the field.

Enter the boot passphrase on the keyboard. <kbd>Backspace</kbd> erases one character and <kbd>Ctrl</kbd> + <kbd>U</kbd> clears the field. Leave time for the network to connect and any tool downloads to finish. After unlocking, the console switches to the keyboard layout saved during setup. A saved Wi-Fi password also becomes available then.

An **idle** worker can accept a job. Compare the name and labels with GitHub, then [run the short test](./first-job.md). If an entry is missing or the host stays offline, [diagnose the startup problem](./troubleshooting.md).
