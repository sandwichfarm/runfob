# A runner you can carry

**21 December 2026 · Naming research**

A live USB for GitHub Actions already exists. The strongest reason to choose this design is the operator’s routine. Prepare the stick on a familiar computer, unlock it once on a spare PC and manage jobs from that PC’s screen. In memory mode, wait for the removal signal and take the stick with you.

## The closest match

[Rightbracket’s usb-gha-runner](https://github.com/Rightbracket/usb-gha-runner/blob/ac451b4265b9a31dd61b892da9df00759cfd18de/README.md) describes a Debian live USB for x86-64 PCs, automatic worker counts, one-job registrations and protection for the PC’s internal drives. Its instructions call for a 64 GB or larger drive, an image writer and a browser-based setup or optional configuration files. Its Sysbox job containers include Docker. Our approved first profile supports trusted shell and JavaScript workflows and excludes Docker actions and service containers.

Emphasize the Rust setup wizard, encrypted profile, local keyboard and controller interface, and explicit removal signal after a verified RAM boot. These are design commitments. Verify them before describing them as working features.

## Other names in this category

| Project | What the project describes | What to emphasize here |
| --- | --- | --- |
| [Noron](https://github.com/thejustinwalsh/noron/blob/main/packages/iso/README.md) | A benchmark appliance with board-specific Armbian releases and locally built server images. | Portable use across compatible UEFI PCs and concurrent general build jobs. |
| [Strict](https://strict.ai/) | A fleet console for spare Macs and Linux hosts using installed user services. | Boot the operating system from the stick and leave the installed OS untouched. |
| [Baremetal](https://baremetal.run/docs) | A cross-platform CLI that connects Mac, Linux KVM or Proxmox runner hosts. | The setup CLI prepares a physical drive. The booted PC has its own local controls. |
| [Fireactions](https://github.com/hostinger/fireactions) and [FlatRun](https://flatrun.dev/product/github-actions-runners/) | Fireactions orchestrates disposable Firecracker VMs. FlatRun offers per-job microVMs or containers on a server. | No virtualization requirement in the proposed shared-kernel profile. Keep the trusted-workflow limit visible. |
| [ephemerd](https://github.com/ephemerd/ephemerd) and [Outrunner](https://github.com/NetwindHQ/gha-outrunner) | Disposable job environments on existing hosts across several operating systems. | One prepared live system with the operator’s selected tools. |

## Naming and visual boundaries

- Choose a distinctive command that works on its own. Keep GitHub out of the product name, domain and symbol. Use plain text to explain compatibility, for example “Run GitHub Actions jobs from a USB drive.”
- [GitHub’s brand toolkit](https://brand.github.com/foundations/logo) rules out implied endorsement, using a GitHub logo as the project icon and combining or changing the logo. Use an original mark. If a permitted GitHub mark links to the repository, keep it secondary and unmodified.
- Avoid “first,” “only,” “zero setup,” “offline runner,” “any PC,” “fully encrypted drive” and “VM isolation.” They conflict with existing projects, required setup, connectivity, hardware limits or the proposed security model. A RAM overlay alone does not establish that a stick can be removed.

## Search scope

Searched the public web and GitHub repository names, descriptions and README files for combinations of “GitHub Actions runner,” “live USB,” “bootable USB,” “live ISO,” “runner appliance” and “bare metal.” The direct match surfaced in a README search. Checking repository names alone missed it. Comparisons reflect the projects’ own documentation. This search cannot establish a name’s legal availability or rule out every competing project.
