# From proposal to a verified release

Prove that a real USB image boots and takes one job before filling out the toolkit catalog. The riskiest steps are selecting the right disk, unlocking reliably across machines and leaving no job state for the next worker.

## Three review points

| Stage | What to decide | What follows approval |
| --- | --- | --- |
| 1 · Technical proposal, approved | Host, supported workflows, credential handling, boot choices, verification and distribution | Research short names and develop visual directions. |
| 2 · Brand, approved | Choose a name and design direction after checking nearby products, repositories, package registries, domains and relevant trademark search tools. Report residual uncertainty. | Make mockups with the chosen identity. |
| 3 · Mockups, approved | Review the setup wizard, boot flow, live dashboard, worker details, settings, failure states, website and docs. | Create a private repository in the sandwichfarm organization under the approved name. Begin implementation. |

Keep revisions at the current stage until approved. Preserve this VitePress project, its approved snapshots and evidence in the repository. Carry approved technical decisions into the repository documentation.

## Build in testable increments

| Increment | Deliverable | Evidence to advance |
| --- | --- | --- |
| 1 · Foundations | Rust workspace, typed profile and manifest, fixture release, signed component checks, encrypted profile reader and writer, continuous tests | Round trip on each setup OS. Wrong password, bad signature, oversize and truncated data fail before any write. |
| 2 · Boot path | Minimal Debian host and worker, EFI menu, initramfs, image-file assembly, USB and safe console | Boot a virtual USB in UEFI. Unlock once. A second disk stays untouched. Reject a damaged root and recover the text console. |
| 3 · Job path | Credential broker, single-slot supervisor, restricted Linux service, ephemeral GitHub listener, cleanup and outage recovery | Exercise an offline fixture and two real jobs in a private test repository. Match distinct runner IDs and prove workspace cleanup. |
| 4 · Portability | Interactive Rust setup, target-specific disk adapters, preload and download, RAM detach, searchable toolkit catalog | Verify native refusal cases before an authorized test write. Boot all six mode combinations. Remove the virtual USB after detachment and finish a job. |
| 5 · Live controls | Multi-worker budget, safe drain, telemetry, rendered GUI, text fallback, keyboard, controller, audio, settings | Test cap changes during assignment, low memory, missing audio, controller hotplug, lost network and UI restart. Capture the README image from the renderer. |
| 6 · Distribution | Versioned installers, signed manifest, private GitHub release, VitePress docs, README, Astro page, Bunny deployment workflow | Install from clean machines, verify the published bytes, check docs and links, smoke-test the live domain and exercise rollback. |

Tests belong in every increment. Keep fixture runs and real GitHub or hardware runs visibly distinct. See [the verification matrix](./verification.md#required-checks).

## Release boundaries

- **Code and binary visibility.** Design for public GitHub Releases. Keep the repository private until its owner announces runfob and changes its visibility. Verify signed downloads with authenticated access during development. The public installer should work without a GitHub login as soon as the release assets are public. Keep job registration credentials separate from release downloads.
- **Physical media.** The build can create and verify disposable images without touching a real drive. Use a specifically designated, erasable USB device for physical trials. A machine passing a UEFI VM test still needs a hardware result before it appears on the support list.
- **Credentials.** Test live registration using a dedicated private test scope. Provision a separate protected signing key for production releases. Keep release, runner and Bunny permissions separate. Never print tokens in commands or check them into the repository.
- **Publication.** Build and verify the site locally before publishing. Report the external audit only after the actual domain responds. Keep the unwritten post out of navigation until its URL exists.

## Definition of done

All intended source, lockfiles, scripts, docs, workflows and licensed assets are pushed to the private repository. Its remote head matches the tested commit. Required CI jobs are green with coverage reports. At least one release has been installed from its distribution channel and booted. The live runner test shows consecutive jobs in clean environments. The published page offers a working installer for its stated audience, and the README shows the running interface. Record any untested platform or hardware combination explicitly.
