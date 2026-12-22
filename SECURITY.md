# Security policy

## Report a concern privately

Use **Security → Report a vulnerability** on [sandwichfarm/runfob](https://github.com/sandwichfarm/runfob/security) when available. Collaborators can open a private advisory or contact a maintainer through an existing private channel. If you have no private channel, ask [sandwich.farm](https://sandwich.farm/) for one without disclosing the issue.

Include the release version, setup OS, boot mode, a redacted description and the smallest safe reproduction. Keep credentials, private repository names, disk images, job logs and sensitive details out of public issues.

## Operate a trusted queue

Use a trusted PC and reviewed jobs in private repositories. A workflow runs with the worker’s authority. Workers share a Linux kernel. Keep untrusted pull requests, Docker workloads and privileged jobs off this queue.

The passphrase protects the profile, including saved credentials, settings and optional history. The boot files remain readable and require firmware that permits unsigned EFI binaries. Keep the drive under your control. If a PC or drive may be compromised, stop assigning jobs, revoke affected credentials from a trusted device, and rebuild with a [verified release](ci/README.md#verify-downloads).

See [security and privacy](docs/security.md), [credential rotation](docs/credentials.md) and [release controls](ci/README.md#keep-signing-and-deployment-separate).
