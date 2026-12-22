---
description: "Revoke credentials after losing a USB or passphrase, rotate GitHub App keys or tokens and verify the replacement profile."
keywords: "lost stolen drive forgot forgotten password boot passphrase recovery rotate key revoke token expired GitHub App"
---

# Lost drive or key

If the USB is lost or may have been copied, revoke the credential it contains immediately. Removing a runner registration alone leaves that credential able to request new workers.

## Revoke access

- **GitHub App.** Ask the App owner to open its settings and [delete the private key](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps) used for that drive. If you cannot identify the key, ask the owner to suspend access while you investigate.
- **Fine-grained token.** In your GitHub developer settings, [delete the token](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens). If someone else owns it, contact that owner.
- **Other secrets.** Rotate any separate private-release token. Follow your network owner’s procedure for any saved Wi-Fi password.

Check runner registrations and recent workflow activity in the affected repositories. Investigate unexpected jobs before resuming. Account for other drives using the same credential.

## Forgotten passphrase

A replacement credential cannot unlock an existing encrypted profile. If the passphrase is unavailable, revoke the old credential and [prepare the drive again](./prepare.md). Writing a replacement profile loses any local history on that drive.

## Planned rotation

If you still control the drive and there is no suspected exposure, create a replacement key or token first. Drain current work, prepare a profile with the new credential, then [verify a test job](./first-job.md). Revoke the old credential when the replacement works.

Keep a record of the credential owner and expiration date separately from the USB. Keep secret values out of the record.
