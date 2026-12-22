//! Linux live-host measurements and worker admission.
//!
//! The supervisor should take its first sample after loading every pack,
//! compute [capacity] once, then check [can_admit] before every registration.
//! Independent worker services report their own cgroup counters.
#![forbid(unsafe_code)]

mod admission;
mod network;
mod resources;
#[cfg(test)]
mod tests;

use std::{collections::VecDeque, fs, net::IpAddr, path::Path, time::Duration};

use anyhow::{Context, Result};
use runfob_core::{Sample, System};

pub use admission::{Capacity, can_admit, capacity};

#[derive(Default)]
pub struct Monitor {
    at: Option<Duration>,
    cpu: Option<Cpu>,
    traffic: Option<network::Traffic>,
    pressure: resources::Pressure,
    history: VecDeque<Sample>,
}

impl Monitor {
    /// Read the live Linux host. Bad or unavailable admission data returns an
    /// error. Optional counters, missing uplinks and first samples are gaps.
    /// Bandwidth is bytes per second. Samples use monotonic seconds since boot.
    pub fn sample(&mut self) -> Result<System> {
        self.sample_at(Path::new("/"), &network::addresses())
    }

    fn sample_at(&mut self, root: &Path, addresses: &[(String, IpAddr)]) -> Result<System> {
        // Linux uptime includes time suspended and is independent of wall-clock
        // changes, including the first time sync after the USB boots.
        let uptime =
            fs::read_to_string(root.join("proc/uptime")).context("Cannot read /proc/uptime")?;
        let seconds = uptime
            .split_ascii_whitespace()
            .next()
            .context("Missing uptime")?
            .parse()?;
        let now = Duration::try_from_secs_f64(seconds)?;
        if self.at.is_some_and(|last| now < last) {
            *self = Self::default();
        }
        let elapsed = now.saturating_sub(self.at.unwrap_or(now));
        let mut system = resources::measure(root, now, &mut self.pressure)
            .context("Cannot measure worker budgets")?;
        let current = fs::read_to_string(root.join("proc/stat"))
            .ok()
            .and_then(|s| Cpu::parse(&s));
        if let (Some(cpu), Some(last)) = (&current, &self.cpu) {
            system.cpu_pct = cpu.percent_since(last);
        }
        self.cpu = current;
        self.traffic =
            network::observe(root, addresses, &mut system, self.traffic.as_ref(), elapsed);
        self.at = Some(now);

        // Replace multiple readings within a second and expire by time. A
        // delayed sampler must not retain an hour of old measurements.
        let second = u32::try_from(now.as_secs()).unwrap_or(u32::MAX);
        while self
            .history
            .front()
            .is_some_and(|s| second.saturating_sub(s.elapsed_secs) >= 60)
        {
            self.history.pop_front();
        }
        if self
            .history
            .back()
            .is_some_and(|s| s.elapsed_secs == second)
        {
            self.history.pop_back();
        }
        self.history.push_back(Sample {
            elapsed_secs: second,
            cpu_pct: system.cpu_pct,
            memory_bytes: Some(system.memory_bytes - system.available_bytes),
            rx_bps: system.rx_bps,
            tx_bps: system.tx_bps,
        });
        system.samples = self.history.iter().cloned().collect();
        Ok(system)
    }
}

/// /proc/stat counts guest and guest_nice in user and nice already.
struct Cpu([u64; 8]);

impl Cpu {
    fn parse(stat: &str) -> Option<Self> {
        let mut fields = stat.lines().next()?.split_ascii_whitespace();
        if fields.next()? != "cpu" {
            return None;
        }
        let mut values = [0; 8];
        for value in &mut values {
            *value = fields.next()?.parse().ok()?;
        }
        Some(Self(values))
    }

    fn percent_since(&self, last: &Self) -> Option<f64> {
        let mut total = 0u128;
        let mut busy = 0u128;
        for (index, (&now, &old)) in self.0.iter().zip(&last.0).enumerate() {
            let ticks = u128::from(now.checked_sub(old)?);
            total += ticks;
            if !matches!(index, 3 | 4) {
                busy += ticks;
            } // idle, iowait
        }
        (total != 0).then(|| 100.0 * busy as f64 / total as f64)
    }
}
