---
description: "Use the keyboard or a gamepad to inspect a worker, adjust sound and limits, save preferences or shut down after current jobs finish."
keywords: "settings keyboard shortcuts gamepad D-pad controller sound mute compact reduced motion pause drain resume shutdown power off save settings"
---

# Settings and controls

Use the keyboard or a gamepad to open worker details and change the session. Use a keyboard to enter the boot passphrase.

## Move around the console

| Action | Control |
| --- | --- |
| Move the selection | Arrow keys or the directional pad |
| Open an item | <kbd>Enter</kbd> or the south face button |
| Return | <kbd>Esc</kbd> or the east face button |
| Inspect previous jobs | <kbd>R</kbd> or the north face button opens [Runs](./history.md) |
| Open Settings | <kbd>S</kbd> or Start |
| Check host details | <kbd>H</kbd> |
| Toggle sound | <kbd>M</kbd> |
| Pause or resume | <kbd>P</kbd> |
| Retry a connection | <kbd>X</kbd> |
| Review shutdown | <kbd>Q</kbd> |

Use the key hints on the current screen. If a controller stops responding, connect a keyboard. [Safe graphics](./boot.md#choose-a-mode) gives you a text console when the graphical dashboard is unusable.

## Change a setting

Open **Settings** on the live dashboard. Check what changed on the host before saving the setting for future boots.

- **Worker limit** caps new registrations. Automatic mode follows available resources. Lowering the limit lets busy jobs finish.
- **Sound** starts muted. Enable cues to hear state changes. The on-screen status remains the place to confirm them.
- **Compact rows** fits more information on the screen. **Reduce motion** limits movement in the interface.
- **Keep run history on USB** controls whether the profile retains [encrypted run summaries](./history.md#keep-summaries-across-boots).

To reuse settings on the next boot, choose **Save defaults** while the profile is attached and writable. Enter the boot passphrase on the keyboard. In memory mode after detachment, changes last only for this session. Use setup to replace credentials or change what goes on the drive.

## Pause or power off

Pause new work if you need the PC to stop accepting jobs temporarily. Resume when you are ready and check that idle workers return.

To finish for the day, choose **Drain and power off**. Wait for active jobs and cleanup to finish. An immediate shutdown can interrupt jobs and leave an offline entry in GitHub. Remove the drive after the PC powers off.
