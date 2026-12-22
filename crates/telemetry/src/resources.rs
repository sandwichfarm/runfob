use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use runfob_core::System;

use crate::admission::{MAX_SLOTS, SLOT_SCRATCH};

fn field<'a>(input: &'a str, key: &str) -> Option<&'a str> {
    input
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find_map(|(name, value)| (name.trim() == key).then(|| value.trim()))
}

pub(crate) fn model(root: &Path) -> String {
    let source = fs::read_to_string(root.join("proc/cpuinfo")).unwrap_or_default();
    field(&source, "model name")
        .or_else(|| field(&source, "Hardware"))
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(96)
        .collect()
}

fn bytes(meminfo: &str, key: &str) -> Result<u64> {
    let value = field(meminfo, key)
        .and_then(|v| v.strip_suffix("kB"))
        .and_then(|kb| kb.trim().parse::<u64>().ok())
        .and_then(|n| n.checked_mul(1024));
    value.with_context(|| format!("Missing or invalid {key} in /proc/meminfo"))
}

fn cpus(list: &str) -> Result<BTreeSet<u16>> {
    let mut ids = BTreeSet::new();
    for part in list.trim().split(',') {
        let (start, end) = part.split_once('-').unwrap_or((part, part));
        let (start, end) = (start.parse::<u16>()?, end.parse::<u16>()?);
        ensure!(start <= end, "Reversed CPU range");
        ids.extend(start..=end);
    }
    Ok(ids)
}

// An absent controller file means that the parent did not enable the
// controller here. Other read errors must never turn a limit into "max".
fn optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[derive(Default)]
pub(crate) struct Pressure {
    blocked: bool,
    events: Option<u64>,
    hold_until: Duration,
}

#[derive(Default)]
struct Stalls {
    some: f64,
    full: f64,
    events: u64,
}

impl Stalls {
    fn observe(&mut self, path: &Path) {
        let Ok(input) = fs::read_to_string(path) else {
            return;
        };
        for line in input.lines() {
            let mut fields = line.split_ascii_whitespace();
            let target = match fields.next() {
                Some("some") => &mut self.some,
                Some("full") => &mut self.full,
                _ => continue,
            };
            if let Some(avg) = fields.find_map(|s| s.strip_prefix("avg10=")?.parse::<f64>().ok()) {
                *target = target.max(avg);
            }
        }
    }

    fn events(&mut self, path: &Path) {
        let Ok(input) = fs::read_to_string(path) else {
            return;
        };
        for line in input.lines() {
            let Some((name, value)) = line.split_once(' ') else {
                continue;
            };
            if matches!(name, "high" | "max" | "oom" | "oom_kill") {
                self.events = self
                    .events
                    .saturating_add(value.parse().unwrap_or_default());
            }
        }
    }
}

impl Pressure {
    fn evaluate(&mut self, now: Duration, stalls: Stalls) -> bool {
        // PSI averages are percentages of stalled time over the prior ten
        // seconds. Require recovery below half the trip level before reopening.
        if self
            .events
            .replace(stalls.events)
            .is_some_and(|last| stalls.events > last)
        {
            self.hold_until = now.saturating_add(Duration::from_secs(10));
        }
        let threshold = if self.blocked { 0.5 } else { 1.0 };
        self.blocked =
            stalls.some >= threshold * 10.0 || stalls.full >= threshold || now < self.hold_until;
        self.blocked
    }
}

pub(crate) fn measure(root: &Path, now: Duration, pressure: &mut Pressure) -> Result<System> {
    let meminfo = fs::read_to_string(root.join("proc/meminfo"))?;
    let mut total = bytes(&meminfo, "MemTotal")?;
    let mut free = bytes(&meminfo, "MemAvailable")?.min(total);
    let status = fs::read_to_string(root.join("proc/self/status"))?;
    let mut allowed = cpus(field(&status, "Cpus_allowed_list").context("Missing CPU affinity")?)?;
    if let Some(online) = optional(&root.join("sys/devices/system/cpu/online"))? {
        let active = cpus(&online)?;
        allowed.retain(|id| active.contains(id));
    }
    let mut quota = f64::INFINITY;
    let mut stalls = Stalls::default();
    stalls.observe(&root.join("proc/pressure/memory"));

    let membership = fs::read_to_string(root.join("proc/self/cgroup"))?;
    let group = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))
        .context("runfob needs a unified cgroup v2 hierarchy")?;
    let path = Path::new(group);
    ensure!(
        path.components().all(|c| matches!(c, Component::Normal(_))),
        "Invalid cgroup path"
    );
    let base = root.join("sys/fs/cgroup");
    ensure!(
        base.join("cgroup.controllers").is_file(),
        "Cannot find cgroup v2 controllers"
    );
    for ancestor in path.ancestors() {
        let dir = base.join(ancestor);
        ensure!(dir.is_dir(), "Cannot inspect a cgroup ancestor");
        if let Some(list) = optional(&dir.join("cpuset.cpus.effective"))? {
            let mask = cpus(&list)?;
            allowed.retain(|id| mask.contains(id));
        }
        if let Some(max) = optional(&dir.join("cpu.max"))? {
            let mut values = max.split_ascii_whitespace();
            let numerator = values.next().context("Missing cgroup CPU quota")?;
            let period: u64 = values
                .next()
                .context("Missing cgroup CPU period")?
                .parse()?;
            ensure!(
                period > 0 && values.next().is_none(),
                "Invalid cgroup CPU quota"
            );
            if numerator != "max" {
                quota = quota.min(numerator.parse::<u64>()? as f64 / period as f64);
            }
        }
        if let Some(max) = optional(&dir.join("memory.max"))?
            && max.trim() != "max"
        {
            let limit = max.trim().parse::<u64>()?;
            let current = fs::read_to_string(dir.join("memory.current"))?
                .trim()
                .parse::<u64>()?;
            total = total.min(limit);
            free = free.min(limit.saturating_sub(current));
        }
        stalls.observe(&dir.join("memory.pressure"));
        stalls.events(&dir.join("memory.events"));
    }

    // Each worker mounts a separate 2 GiB tmpfs. The free space of /run
    // itself has no bearing on the capacity of those child mounts.
    let scratch = total.min(SLOT_SCRATCH * u64::from(MAX_SLOTS));
    let mounts = fs::read_to_string(root.join("proc/self/mountinfo"))?;
    let used = scratch_used(root, &mounts, allocated_bytes);
    Ok(System {
        effective_cpus: quota.min(allowed.len() as f64),
        memory_bytes: total,
        available_bytes: free,
        memory_pressure: pressure.evaluate(now, stalls),
        scratch_bytes: scratch,
        scratch_free_bytes: scratch.saturating_sub(used).min(free),
        uptime_secs: now.as_secs(),
        model: model(root),
        ..System::default()
    })
}

fn scratch_used(root: &Path, mounts: &str, usage: impl Fn(&Path) -> Option<u64>) -> u64 {
    mounts
        .lines()
        .filter_map(|line| {
            let (fields, fs) = line.split_once(" - ")?;
            if !fs.starts_with("tmpfs ") {
                return None;
            }
            let path = fields.split_ascii_whitespace().nth(4)?;
            let slot = path
                .strip_prefix("/run/runfob/slots/")?
                .strip_suffix("/scratch")?
                .parse::<u8>()
                .ok()?;
            if !(1..=MAX_SLOTS).contains(&slot) {
                return None;
            }
            // If a mounted tmpfs cannot be measured, debit the whole allowance.
            let used = usage(&root.join(path.trim_start_matches('/'))).unwrap_or(SLOT_SCRATCH);
            Some(used.min(SLOT_SCRATCH))
        })
        .fold(0, u64::saturating_add)
}

#[cfg(unix)]
fn allocated_bytes(path: &Path) -> Option<u64> {
    let stat = nix::sys::statvfs::statvfs(path).ok()?;
    allocated(stat.blocks(), stat.blocks_free(), stat.fragment_size())
}

#[cfg(not(unix))]
fn allocated_bytes(_: &Path) -> Option<u64> {
    None
}

// statvfs uses different integer widths on Darwin and Linux.
#[cfg(unix)]
fn allocated(blocks: impl Into<u64>, free: impl Into<u64>, size: impl Into<u64>) -> Option<u64> {
    blocks
        .into()
        .checked_sub(free.into())?
        .checked_mul(size.into())
}

#[cfg(all(test, unix))]
#[test]
fn statvfs_uses_allocated_fragments_and_rejects_bad_counters() {
    assert_eq!(allocated(10u32, 7u32, 4096u64), Some(12288));
    assert_eq!(allocated(1u64, 2u64, 4096u64), None);
    assert_eq!(allocated(u64::MAX, 0u64, 4096u64), None);
}
