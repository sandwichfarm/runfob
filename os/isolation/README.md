# Worker lifecycle

runfob starts a separate systemd service for each GitHub Actions job. Use it with reviewed workflows on trusted machines. Workers share the host kernel. This profile supports shell commands, JavaScript actions and the selected toolchains. It omits Docker, privileged builds, service containers and sudo.

## Host contract

Install `runfob-slot` as `/usr/lib/runfob/slot` with mode 0755 and `worker.py` as `/usr/lib/runfob/worker.py` with mode 0644. Both belong to root. The host supervisor invokes the helper as root in the host mount and network namespaces. Never install the helper setuid. Keep the fixture and tests off production images.

The Debian 13 host needs systemd 257, Python 3, iproute2, nftables, util-linux and mount. The kernel must support cgroups v2 including memory, swap, tasks and CPU control, seccomp, private user, mount, IPC, network and PID namespaces, veth pairs, nftables with masquerading and route lookups, OverlayFS and tmpfs with `noswap`. Assign locked host users and groups `runfob1` through `runfob16` numeric IDs 61001 through 61016 respectively. Keep these accounts free of supplementary groups.

Mount the verified worker image read-only at `/run/runfob/bundles/worker`. Mount selected read-only tool packs under `/run/runfob/bundles/{native,rust,python,node}`, omitting unselected directories. The helper merges the available layers in that order over the worker image. The worker needs Python 3 with TLS, a CA bundle, a shell, a runnable `/opt/actions-runner/bin/Runner.Listener` and regular files for passwd, group, hosts and resolv.conf under `/etc`.

## Commands

Each command uses a decimal slot number from 1 through 16. A nonzero exit means the requested operation failed. Treat an uncertain launch as consumed and clean it up before registering a replacement.

| Command | Behavior |
| --- | --- |
| `slot prepare 1` | Create the workspace and network, start the isolated service, verify effective identity, namespaces, quotas and worker-side TLS to `api.github.com`. Return when the service can accept a JIT registration. |
| `slot launch 1` | Accept only the base64 `encoded_jit_config` on standard input, optionally followed by one newline. Close stdin after writing. Maximum 96 KiB. Return when the child accepts the handoff. |
| `slot status 1` | Return one JSON record. |
| `slot poll 1 4 5` | Return one JSON object keyed by decimal slot strings. Request 1–16 distinct slots. One systemd query serves the batch. |
| `slot cleanup 1` | Stop the whole cgroup, remove network resources and discard all mounts. A second cleanup of a clean slot succeeds. Quarantine any slot whose cleanup fails. |

Ask GitHub for a registration only after preparation succeeds. Write it from the supervisor through a pipe. Never place a personal access token, App key, installation token or registration in command arguments. PID 1 opens the private FIFO for up to five minutes. It passes only the one-use registration to the [runner listener](https://github.com/actions/runner/blob/v2.339.1/src/Runner.Listener/CommandSettings.cs#L101-L129) in `ACTIONS_RUNNER_INPUT_JITCONFIG`. The job and its listener share a trust boundary.

## Status

```json
{
  "state": "busy",
  "job": {
    "repo": "example/project",
    "run_id": 42,
    "attempt": 2,
    "job_id": 0,
    "name": "linux",
    "workflow": "Checks",
    "git_ref": "refs/heads/main",
    "commit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
  },
  "cpu_usec": 1200000,
  "memory_bytes": 1073741824,
  "scratch_bytes": 65536,
  "rx_bytes": 98304,
  "tx_bytes": 32768
}
```

`waiting` covers preparation and listener startup. `listening` follows the listener’s ready message. A job-start message or hook moves the slot to `busy`. A successful listener exit yields `finished`. An unsuccessful exit, missing slot or malformed report yields `failed`. Job outcome requires separate confirmation from GitHub.

The [job-start hook](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/run-scripts) writes one fixed-size record. `job` stays null until metadata arrives and may remain null if the hook fails. `name` comes from `GITHUB_JOB`, which is a workflow key. The numeric `job_id` remains zero until the supervisor obtains it independently. Treat all worker-reported fields as untrusted display data. Authenticate repository scope and runner identity separately before any privileged API lookup.

Counters may be absent after teardown. CPU time and network bytes are cumulative. Memory and scratch are instantaneous byte counts. Network directions are from the worker’s perspective.

## Limits and network

Each service receives a two-CPU quota, 3584 MiB memory pressure threshold, 4 GiB hard memory limit, zero swap and at most 1024 tasks. Home, work, temporary directories, shared memory and the writable runner layer share one 2 GiB tmpfs with 131072 inodes. That storage counts toward the memory limit. The cgroup is `/sys/fs/cgroup/system.slice/runfob-slot-N.service`. Scratch is `/run/runfob/slots/N/scratch`.

The live host reserves `198.19.254.0/24` for one /30 network per slot and `rfsN` for the host veth and network namespace. An nftables table named `inet runfob_slots` owns the host forwarding policy while slots exist. The helper enables IPv4 forwarding only after installing default-deny rules and restores the previous value after the final cleanup. Allow DNS to the chosen resolvers and public IPv4 TCP port 443 through the original gateway. Block inbound connections, other workers, host services, attached networks, metadata addresses and IPv6 forwarding. A changed gateway requires a fresh slot. Public HTTPS and DNS can still carry sensitive data out of a job.

## Tests

Run the nonprivileged suite from the repository root with Python 3.9 or later.

```sh
python3 -B -m unittest discover -s os/isolation -p 'test_*.py'
```

To measure the two installed scripts, run the same suite with [coverage.py](https://coverage.readthedocs.io/). These tests use temporary files and stand-ins for privileged Linux commands. The separate VM test exercises the kernel and systemd.

```sh
python3 -B -m coverage run --branch \
  --include='*/os/isolation/runfob-slot,*/os/isolation/worker.py' \
  -m unittest discover -s os/isolation -p 'test_*.py'
python3 -B -m coverage report --fail-under=100 -m
```

For the integration test use a disposable Debian 13 VM with the helper installed, the reserved users configured, OpenSSL and no active jobs. Use its serial console. The fixture temporarily changes the VM’s default route, DNS, mounts and firewall. Never run this fixture on a workstation or a host carrying real credentials.

```sh
python3 -IB os/isolation/offline-smoke --disposable-vm
```

The test creates a private DNS server, a TLS server with a temporary certificate trusted by the fixture workers, and two synthetic listeners. It exercises isolation checks, launches, job hooks, batch polling, rejection of duplicate registrations and cleanup without contacting GitHub. It checks that one slot stays active during sibling teardown, then reuses a slot with an empty workspace. The fixture can overlay an existing mounted worker or build a temporary root from the VM’s Python runtime. A real GitHub job and physical USB boot require separate verification.
