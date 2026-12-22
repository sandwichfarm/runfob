---
description: "Replace a runfob USB image, test a new release on a separate drive and return to a known working version when necessary."
keywords: "updates upgrade release rollback restore old version image stale runner reinstall signing invalid"
---

# Update or roll back

Keep the working drive intact while testing another release. A second USB gives you a way back if the new one cannot boot this PC.

## Prepare a replacement

1. Record your nonsecret choices, including the repository, runner group if used, labels, toolkits and worker ceiling. Keep credentials and passphrases out of these notes.
2. Check the [release notes and assets](https://github.com/sandwichfarm/runfob/releases). Confirm that the release includes the CLI for your setup machine and the matching signed image files. [Review the checks](./security.md#release-integrity).
3. [Drain the old PC](./settings.md#pause-or-power-off) and remove its drive. Put it somewhere safe before attaching the new USB to the setup computer.
4. [Install the new CLI](./install.md) and [prepare the second USB](./prepare.md). Use a distinct test label and a dedicated credential so you can revoke one drive independently.
5. Boot the replacement. Run the [manual workflow](./first-job.md) with the test label and check for a fresh idle worker afterward.

## Decide which drive to keep

If the test succeeds, route reviewed workflows to the new label. [Revoke the old credential](./credentials.md) once the old drive is retired.

If the test fails, drain and stop the replacement, then reconnect the previous drive. Restore the workflow’s previous labels. Confirm that GitHub shows a matching idle runner and that the manual job completes. Revoke the replacement credential if you discard the test drive.

Rollback requires a still-trusted image and valid credentials. GitHub can stop assigning work to an [outdated runner](https://docs.github.com/en/actions/reference/runners/self-hosted-runners). If the old release is no longer suitable, keep the queue paused and prepare a current image.
