<script setup>
import Capacity from './.vitepress/theme/Capacity.vue'
</script>

# How many jobs can this PC run?

Try the same machine with its tools on the USB drive and in memory. In this example, copying 3 GiB of images into RAM takes one worker offline. The numbers illustrate a proposed policy for small builds. Hardware measurements will follow.

<Capacity />

## Why the smallest number wins

Each slot needs two CPUs, 4 GiB of memory and a workspace allowance of 2 GiB. That workspace lives in memory and counts toward the 4 GiB. Reserve half a CPU and another 1 GiB for the host. A machine needs to meet every limit before it can accept even one job.

The example starts with 13 GiB available after boot, before copying any extra images. USB mode leaves 12 GiB after the host reserve. Three workers fit. Copying another 3 GiB into memory leaves 9 GiB for jobs. Two workers fit, with 1 GiB left over.

The live system will read memory **after** loading images. It must avoid subtracting the same bytes twice. It will also check CPU quotas, affinity, storage and outstanding reservations. See [the resource policy](./isolation.md#how-many-workers-fit) for the calculation and enforcement rules.

## What changes during a job

The operator can pause new jobs or lower the worker limit. Idle listeners retire first. Busy workers finish before their slots disappear. The supervisor also pauses new registrations under sustained memory pressure. If cleanup fails, the affected slot stays unavailable until the system can prove it is clean.

A build that needs more scratch space or RAM than a slot allows can fail even on an otherwise idle PC. The setup wizard should display those limits before writing a drive.
