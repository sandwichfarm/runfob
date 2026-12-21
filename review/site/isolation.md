# Worker isolation and capacity

## Trust boundary

Give each job a fresh Linux environment on a trusted machine. A GitHub just-in-time (JIT) runner accepts at most one job. Its registration disappearing does nothing to erase files or terminate a background process. Even a private repository can run unreviewed code from a fork. Start with trusted private repositories, reviewed workflow inputs and tightly scoped `GITHUB_TOKEN` permissions. Restrict an organization runner group to the intended repositories and workflows. A `runs-on` label selects a machine and grants no access control. [GitHub’s security guidance](https://docs.github.com/en/actions/reference/security/secure-use#hardening-for-self-hosted-runners) and [runner group policies](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access) describe these limits.

| Option | Cost and consequence |
| --- | --- |
| Separate working directories under one account | Low overhead. Jobs could read each other’s files and inspect other processes. Reject. |
| **One sandboxed systemd service per job** | Uses the existing [Debian 13 systemd](https://packages.debian.org/trixie/systemd) and works without hardware virtualization. Jobs share the host kernel. Use for trusted shell, JavaScript and build-tool workflows. |
| Docker on the live host | Sharing a privileged [daemon socket](https://docs.docker.com/engine/security/#docker-daemon-attack-surface) would allow a job to mount the host filesystem. Exclude it. |
| Disposable KVM guests | A stronger separation with additional memory, guest-image maintenance and firmware requirements. A potential later profile for guest-local Docker. [QEMU’s security model](https://www.qemu.org/docs/master/system/security.html) requires hardware acceleration and a supported machine type. |

[GitHub requires Linux and Docker](https://docs.github.com/en/actions/tutorials/use-containerized-services/use-docker-service-containers) for job containers, service containers and Docker actions. The baseline cannot run these, privileged builds, or jobs requiring `sudo`. Document this before device selection. Avoid advertising a Docker label. A generic matching job can still be dispatched and fail, so show how to target a compatible profile in workflow YAML.

## One service per job

1. **Prepare the worker image.** Both USB and runtime-download profiles use the same verified read-only SquashFS worker tree, separate from the live host. Verify a downloaded pack before mounting it. In RAM mode account for the actual resident images. Give each slot a private, byte- and inode-limited, non-swapping tmpfs for home, temp, work, caches and an [OverlayFS](https://docs.kernel.org/filesystems/overlayfs.html) upper layer over the runner directory. The [runner writes configuration files](https://github.com/actions/runner/blob/v2.339.1/src/Runner.Listener/Runner.cs#L217-L243) there. Keep internal disks unmounted, disable host swap and automount, and expose no physical disks to jobs.
2. **Isolate the service.** Select its prepared tree via `RootDirectory=`. Use a distinct unprivileged UID per active slot, `PrivatePIDs=yes` with a minimal init to reap children, `PrivateUsers=yes`, `PrivateIPC=yes`, `PrivateDevices=yes`, `NoNewPrivileges=yes`, an empty capability set and explicit writable paths. Protect kernel settings and cgroups. Disable host log socket mounts and exclude D-Bus, the vault, host home directories, other jobs and the settings socket. [Debian’s systemd.exec manual](https://manpages.debian.org/trixie/systemd/systemd.exec.5.en.html) warns that some controls can be ignored without kernel support. Check the effective namespaces, mounts and limits before requesting any registration. Stop admission if an isolation check fails.
3. **Filter traffic.** Give each slot a [network namespace](https://man7.org/linux/man-pages/man7/network_namespaces.7.html) selected by `NetworkNamespacePath=` and a private veth pair. Apply [nftables](https://manpages.debian.org/trixie/nftables/nft.8.en.html) input and forwarding rules before the link comes up. Default deny, allow a designated DNS resolver, outbound public HTTPS and replies to those connections. Block host services, peers, attached LANs, private and link-local addresses, metadata endpoints and unsolicited inbound traffic. Filter both IP families or disable the unfiltered family. Recheck after network changes. Test [GitHub’s required domains](https://docs.github.com/en/actions/reference/runners/self-hosted-runners#communication) and package registries. Public HTTPS still permits data exfiltration. Private mirrors and SSH need explicit network policy.
4. **Give the slot its own registration.** A separate host broker holds the App key or token. Pass only this slot’s JIT blob through a private pipe to a launcher that sets `ACTIONS_RUNNER_INPUT_JITCONFIG` for the listener child alone. The [pinned listener implementation](https://github.com/actions/runner/blob/v2.339.1/src/Runner.Listener/CommandSettings.cs#L101-L129) consumes the variable. Test that behavior on upgrades. Treat the listener, its credentials and its job as one trust domain. Keep durable secrets, exporter credentials and other slots’ registrations out of it.
5. **Discard the environment.** On completion, cancellation or failure, stop the [whole service cgroup](https://manpages.debian.org/trixie/systemd/systemd.kill.5.en.html), confirm it is empty, remove the network namespace and discard all writable layers. Quarantine a slot whose cleanup fails. Never reuse its state.

## How many workers fit

Proposed starting policy for small builds, pending measurements. Measure **after** boot and pack loading, before starting workers. Use effective CPU affinity and the tightest ancestor quota, [MemAvailable](https://docs.kernel.org/filesystems/proc.html) bounded by remaining ancestor memory limits, and the space budget available for workspaces. Cap by the operator’s target.

```text
cpu slots     = floor(max(0, effective CPUs − 0.5) / 2)
memory slots  = floor(max(0, available GiB − 1) / 4)
scratch slots = floor(available scratch GiB / 2)
target        = min(operator cap, cpu slots, memory slots, scratch slots)
```

Each 4 GiB budget includes up to 2 GiB of writable tmpfs. Available scratch is the session’s configured workspace allowance, bounded by any backing volume’s free space. The scratch check enforces a storage limit without subtracting these bytes a second time from RAM. A [tmpfs size limit](https://docs.kernel.org/filesystems/tmpfs.html) reserves no physical memory. Reserve the full per-slot budget in the scheduler before registration, including idle listeners, and limit inodes as well as bytes. Account for staging files separately if the host creates them outside the job’s cgroup.

With eight effective CPUs, 13 GiB available memory, 8 GiB scratch and a cap of four, three workers fit. If copying packs into RAM leaves 10 GiB available, only two fit. When no slot fits, show the limiting resource and offer a smaller profile or USB boot. Never round up to one.

[Enforce limits per service](https://manpages.debian.org/trixie/systemd/systemd.resource-control.5.en.html) with `CPUQuota=200%`, `MemoryHigh=` below `MemoryMax=4G`, `MemorySwapMax=0` and a task ceiling. Use a fixed boot budget plus a reservation ledger. At every admission, check current headroom against the new slot and the **unused** commitments of existing slots. Observe [cgroup events](https://docs.kernel.org/admin-guide/cgroup-v2.html) and [memory pressure](https://docs.kernel.org/accounting/psi.html). Pause replacement during sustained pressure and resume after recovery. Keep existing job limits stable. Reducing the cap retires idle listeners first, lets active jobs finish and suppresses replacement. A racing assignment may finish before the new cap takes effect.

## Release checks

- Boot with a sentinel internal disk and verify it stays unmounted and unchanged. Run two workers concurrently. Neither should see the other’s processes, scratch, secret canary, host devices or control socket.
- Check outbound GitHub and registry access, blocked LAN and metadata traffic, both IP families and a network change. Removing a required control must prevent registration.
- Exercise exact resource thresholds, fractional CPU quotas, scratch exhaustion, out-of-memory events, canceled jobs with background children and a cap reduction during assignment. The next job must begin empty.
