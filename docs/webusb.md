---
description: "Learn which settings the browser can plan and why a local program must write a boot image to an ordinary USB stick."
keywords: "WebUSB browser web flashing USB planner local program web setup direct disk privacy command"
---

# Why can’t the website flash my USB?

An ordinary USB stick exposes a mass storage interface. The [WebUSB specification](https://wicg.github.io/webusb/) protects that interface from direct access by a website. Copying an image file into a folder on the drive also leaves its existing boot layout in place.

## What can I do in a browser?

Open [Plan USB](https://runfob.sandwich.farm/#plan). Choose toolkits, a worker limit and whether to preload the tools or download them at boot. The planner uses those choices to prepare a command for the local Rust CLI.

For instance, choosing Node.js and Python, downloads at boot and a ceiling of two workers gives you this plan.

```sh
runfob setup --tools node,python --delivery download --workers 2
```

## What stays on my computer?

Only the CLI asks for GitHub credentials, the boot passphrase and any Wi-Fi password. It inspects attached drives, lets you check the selected device and verifies the write. Keep secrets out of the web form and command line.

[Install runfob](./install.md), then run the command in your terminal. Review the [disk confirmation](./prepare.md#check-the-disk-before-you-confirm) before allowing the write.
