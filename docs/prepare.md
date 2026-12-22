---
description: "Select toolkits, protect the profile with a passphrase, identify the correct USB drive and check the written image before boot."
keywords: "wizard USB media write erase verify failed read-back keyboard layout wifi Wi-Fi tools preload download disk serial eject"
---

# Prepare the USB

Back up every volume on the target drive. Writing the image erases the entire device. Disconnect other removable drives so there is less chance of choosing the wrong one.

## Build a plan

[Install the CLI](./install.md) and [prepare your credential](./connect.md). Open the wizard with `runfob setup`, or bring in a plan from the [web planner](https://runfob.sandwich.farm/#plan). This example selects all four toolkits and lets the live host choose the worker count.

```sh
runfob setup --tools node,python,rust,native --delivery preload --workers auto
```

The flags preselect editable defaults. In **Choose toolkits**, type to filter the list. Move with the arrow keys, press <kbd>Space</kbd> to toggle a toolkit and <kbd>Enter</kbd> to accept. For a shell test, `--tools none` skips the optional bundles. The [CLI reference](./reference.md#toolkit-choices) lists the tools included with the worker.

| Delivery | When to use it |
| --- | --- |
| Preload on USB | Put the worker and selected toolkits on the USB. Choose this to avoid fetching them at each boot. |
| Download at boot | Fetch the worker and toolkits into RAM after unlocking. Allow space in memory and time on the network. |

The wizard shows the minimum drive size, staging space and download per boot. Both choices require access to GitHub. [Running from memory](./boot.md) is a separate choice you make at boot.

## Protect the profile

1. Check that the wizard has verified read access to the intended GitHub target. The first registration at boot checks write access.
2. In **Set boot defaults**, use wired networking for a first boot when possible. Open **Network** to save Wi-Fi details. The host can read them after unlock.
3. Choose the US, German or Hungarian keyboard layout. The [unlock screen starts in US layout](./boot.md#unlock-locally), so select German or Hungarian there before typing if needed. Under **Extra runner labels**, add a routing label such as `orchard`. Choose **Keep these settings** when the summary is correct.
4. Enter the boot passphrase twice. Use a long, unique phrase of 12 to 256 bytes without control characters. Keep a separate recovery copy in a password manager. [Losing it requires a new profile](./credentials.md).

## Check the disk before you confirm

Use `runfob devices` to inspect available targets before you open setup. The wizard also lists them under **Select a destination**. Compare the model, capacity, serial suffix and listed volumes with the physical USB. If two drives look alike, disconnect one and choose **Refresh USB list**. You can also choose **Create a new disk image** to write to a new file.

On macOS and Linux, the drive must report itself as removable. On Windows, the list can also include fixed disks connected over USB, such as an external SSD. Disconnect any backup drives before selecting a destination.

The final review looks like this excerpt from a setup test. The repository and device are examples. This test used no extra labels. If you chose `orchard`, check it appears on the **Extra labels** line.

```text
08 / 08   Review before writing
GitHub        orchard/api · fine-grained token
Toolkits      node, python, rust
Delivery      preload on USB
Defaults      Wired DHCP · keyboard us · workers 4 · muted
Extra labels  none
Profile       encrypted at rest · passphrases match
Destination   Test drive · USB · 32.0 GB · …8C42 · FIELD
```

> **The next write replaces the disk contents.** If the expected drive is missing, the model has changed or any listed volume holds files you need, cancel. Never choose another disk just to move past this step.

Choose **Verify the release and prepare the profile**. After verification, type the confirmation shown for the intended device. Keep it attached and powered until the wizard reports **USB verified and ejected**. Then [boot the spare PC](./boot.md).

## If the write stops

A disconnect, reported write failure or read-back mismatch leaves an incomplete drive. Do not boot it. Reconnect it directly to the computer, check the identifier again and repeat the entire write. If verification keeps failing, try a different drive. Proceed only after a successful check.
