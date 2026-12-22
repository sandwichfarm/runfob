---
description: "Read live worker states, check CPU, memory and traffic, and set a safe limit for jobs on the spare PC."
keywords: "live dashboard console system information CPU load memory throughput metrics network worker ceiling capacity slots idle busy draining scratch"
---

# Workers and limits

A worker takes one job. After the job ends, the host cleans up that worker and can register a replacement. The number of available slots depends on the PC and the memory left after boot.

## Read the dashboard

Select a worker and open its details. Check the runner name, job, elapsed time and resource use. If GitHub has not supplied job information yet, use the runner name to match the worker in the repository’s runner list.

| State | What it means |
| --- | --- |
| Preparing or registering | The host is getting a new worker ready. Wait for it to become idle. |
| Idle | This worker is listening for a matching job. |
| Running | The worker has a job. Check GitHub for its live log. |
| Draining | The host is winding down the slot. Let active work finish. |
| Cleaning | The host is clearing the previous job’s writable files. |
| Paused or blocked | Check the host message. A paused queue needs a resume, while a blocked worker may need [recovery](./troubleshooting.md#cleanup-failed). |

## How many jobs fit?

After the tools load, automatic mode reserves half a CPU and 1 GiB of RAM for the host. A slot needs two effective logical CPUs, 4 GiB of RAM and room for 2 GiB of temporary files. That workspace counts toward the 4 GiB.

Capacity follows the smallest of the CPU, memory, workspace and worker limits. For example, eight available CPUs leave room for three slots. With 13 GiB of available RAM, 12 GiB remain for those slots. If copying images into RAM uses another 3 GiB, only two workers fit. Setting a higher ceiling cannot create more memory.

RAM used by copied images, tool downloads and temporary job files competes with the jobs themselves. If capacity falls short in memory mode, try USB mode with tools preloaded. A job that exceeds its own workspace limit can still fail on an otherwise idle PC.

## Read system statistics

Press <kbd>H</kbd> or open **Settings → System & network**. Check the active network interface and address before interpreting the traffic counters.

- **CPU** shows how busy the PC is. A quiet worker can still be waiting for a network request or an external service.
- **Memory** shows how much RAM remains available. Check it after downloads and before raising the worker limit.
- **Network** shows incoming and outgoing traffic over time. Machine traffic can include downloads for other workers. Treat a missing reading as unavailable.

Open [Settings](./settings.md) to lower the limit or pause new work. To investigate a slow job after it finishes, open [Run history](./history.md).
