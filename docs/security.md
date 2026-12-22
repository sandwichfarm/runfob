---
description: "Understand what runfob encrypts, which workflows can use the runner, how releases are verified and where to report a problem."
keywords: "security trust boundary trusted workflow private repository Docker containers privileged root secrets credentials data retention release signature SBOM report vulnerability"
---

# Security and privacy

Use a PC, a network and private workflows you trust. A job executes code on the worker. Anyone who can influence a build script, dependency or workflow can affect what runs there.

## Which jobs fit?

| Example | Decision |
| --- | --- |
| A reviewed shell step that runs tests with preloaded tools | A good first candidate. Check the job fits the worker limits. |
| A reviewed JavaScript action | Check its runtime, dependencies and required network access. Pin external actions to reviewed commits. |
| A job with `services: postgres`, a job container or a Docker-based action | Use a runner with Docker support. |
| A job that calls `sudo` or requires privileged devices | Choose a host designed for that access. |
| A build of unreviewed fork code, even when triggered from a private workflow | Keep it off this runner. |

A private repository can still run untrusted code. Review checkout targets and third-party actions. Limit the workflow’s own token and secrets. See [GitHub’s secure use guidance](https://docs.github.com/en/actions/reference/security/secure-use) before admitting more repositories.

## What the passphrase protects

- **Encrypted profile.** GitHub credentials, saved Wi-Fi details, defaults and any retained run summaries live in a separate 16 MiB partition encrypted with age. The passphrase unlocks it on the PC.
- **Readable media.** The boot files, operating system and preloaded toolkit images remain readable. Store no personal files or secrets alongside them.
- **Live session.** The host needs access to credentials while running. Keep the physical PC under your control. If a drive may have been modified while unattended, avoid entering the passphrase. [Revoke credentials](./credentials.md) and build new media on a trusted computer.

A worker takes one job before cleanup. Temporary job files use memory. [Local history](./history.md) defaults to the current boot, and the optional encrypted summaries omit raw logs. GitHub retains its own records under the repository’s policy.

## Release integrity

Use a matching CLI and image release from [sandwichfarm/runfob](https://github.com/sandwichfarm/runfob/releases). The signed `release.json` describes the exact image files for one version. Its detached `release.json.sig` authenticates the manifest. The CLI checks the signature and the listed lengths and SHA-256 digests before using image files.

The base image set includes `efi.img`, `host.squashfs` and `worker.squashfs`. The optional images are `node.squashfs`, `python.squashfs`, `rust.squashfs` and `native.squashfs`. Review the release’s software bill of materials when evaluating included dependencies.

A failed signature or file check means you should stop. Obtain the matching release again from the repository. Never bypass verification or combine files from different versions. Download integrity and the PC’s [firmware boot policy](./boot.md#check-the-pc) answer different questions.

## Report a problem

For a security concern, follow the project’s [security policy](https://github.com/sandwichfarm/runfob/security/policy). Collaborators on a private repository can use a private security advisory or contact the maintainer directly. Keep vulnerability details, credentials, private repository names and logs out of public issues.

For an ordinary bug, include the CLI version, setup OS, boot mode, a redacted error and the smallest steps that reproduce it. Check the [project repository](https://github.com/sandwichfarm/runfob) for known issues first.
