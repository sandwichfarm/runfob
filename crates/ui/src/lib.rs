//! Shared, device-independent view model for the live console.
//! Renderers see only the mask length when the operator unlocks the profile.
pub use runfob_core::*;

use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Workers,
    Runs,
    Report,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    None,
    Worker,
    Settings,
    Host,
    Save,
    Shutdown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    Current,
    Saved,
    All,
}

impl Period {
    pub fn label(self) -> &'static str {
        match self {
            Self::Current => "This boot",
            Self::Saved => "Saved boots",
            Self::All => "All boots",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Newest,
    Duration,
    Memory,
}

impl Order {
    pub fn label(self) -> &'static str {
        match self {
            Self::Newest => "Newest first",
            Self::Duration => "Longest first",
            Self::Memory => "Highest peak",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Metric {
    #[default]
    Cpu,
    Memory,
    Received,
    Sent,
}

impl Metric {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "Memory",
            Self::Received => "Received",
            Self::Sent => "Sent",
        }
    }
    pub fn value(self, sample: &Sample) -> Option<f64> {
        match self {
            Self::Cpu => sample.cpu_pct,
            Self::Memory => sample.memory_bytes.map(|n| n as f64),
            Self::Received => sample.rx_bps.map(|n| n as f64),
            Self::Sent => sample.tx_bps.map(|n| n as f64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Workers,
    Sound,
    Compact,
    Motion,
    History,
    Host,
    Save,
    Pause,
    Retry,
    Shutdown,
}

impl Setting {
    pub fn label(self) -> &'static str {
        match self {
            Self::Workers => "Worker limit",
            Self::Sound => "Sound",
            Self::Compact => "Compact rows",
            Self::Motion => "Reduce motion",
            Self::History => "Keep run history on USB",
            Self::Host => "System & network",
            Self::Save => "Save defaults",
            Self::Pause => "Pause intake",
            Self::Retry => "Retry connection",
            Self::Shutdown => "Drain and power off",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ui {
    pub snapshot: Snapshot,
    pub screen: Screen,
    pub panel: Panel,
    pub worker: usize,
    pub selected: usize,
    pub setting: usize,
    pub metric: Metric,
    pub step: Option<usize>,
    pub compare: bool,
    pub slot: Option<u8>,
    pub period: Period,
    pub outcome: Option<Outcome>,
    pub order: Order,
    pub peak: bool,
    pub gamepad: bool,
    pub mask_len: usize,
    pub notice: String,
    pub shutdown_confirm: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub canceled: usize,
    pub skipped: usize,
    pub unknown: usize,
    pub median: u32,
    pub seconds: u64,
    pub rate: Option<u8>,
}

impl Summary {
    /// Includes every completed job in the denominator, even unverified ones.
    pub fn from_runs<'a>(runs: impl IntoIterator<Item = &'a Run>) -> Self {
        let mut stats = Self::default();
        let mut durations = Vec::new();
        for run in runs {
            stats.total += 1;
            stats.seconds += u64::from(run.duration_secs);
            durations.push(run.duration_secs);
            match run.outcome {
                Outcome::Passed => stats.passed += 1,
                Outcome::Failed => stats.failed += 1,
                Outcome::Canceled => stats.canceled += 1,
                Outcome::Skipped => stats.skipped += 1,
                Outcome::Unknown => stats.unknown += 1,
            }
        }
        let count = stats.total;
        if count > 0 {
            durations.sort_unstable();
            let a = u64::from(durations[(count - 1) / 2]);
            let b = u64::from(durations[count / 2]);
            stats.median = (a + b).div_ceil(2) as u32;
            stats.rate = Some(((100 * stats.passed + count / 2) / count) as u8);
        }
        stats
    }
}

fn finished(run: &Run) -> (u64, u64) {
    (
        run.started.saturating_add(u64::from(run.duration_secs)),
        run.id,
    )
}

impl Ui {
    pub fn new(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            ..Self::default()
        }
    }

    pub fn settings(&self) -> Vec<Setting> {
        use Setting::*;
        let mut items = vec![Workers, Sound, Compact, Motion];
        if !self.snapshot.detached {
            items.push(History);
        }
        items.push(Host);
        if !self.snapshot.detached {
            items.push(Save);
        }
        items.extend([Pause, Retry, Shutdown]);
        items
    }

    pub fn current_worker(&self) -> Option<&Worker> {
        self.snapshot.workers.get(self.worker)
    }

    /// The chart and counts respect boot and worker filters. The outcome
    /// selector only restricts the rows, so the denominator stays visible.
    pub fn scoped(&self) -> Vec<&Run> {
        let mut runs: Vec<_> = self
            .snapshot
            .runs
            .iter()
            .filter(|r| {
                let current = r.boot_id == self.snapshot.boot_id;
                let in_period = match self.period {
                    Period::Current => current,
                    Period::Saved => !current,
                    Period::All => true,
                };
                in_period && self.slot.is_none_or(|s| s == r.slot)
            })
            .collect();
        runs.sort_by_key(|r| Reverse(finished(r)));
        runs
    }

    pub fn summary(&self) -> Summary {
        Summary::from_runs(self.scoped())
    }

    pub fn runs(&self) -> Vec<&Run> {
        let mut runs = self.scoped();
        runs.retain(|r| self.outcome.is_none_or(|o| o == r.outcome));
        match self.order {
            Order::Newest => (),
            Order::Duration => runs.sort_by_key(|r| Reverse(r.duration_secs)),
            Order::Memory => runs.sort_by_key(|r| Reverse(r.peak_memory_bytes)),
        }
        runs
    }

    pub fn current_run(&self) -> Option<&Run> {
        self.runs().get(self.selected).copied()
    }

    pub fn previous(&self) -> Option<&Run> {
        let run = self.current_run()?;
        let job = &run.job;
        if job.name.is_empty() || job.git_ref.is_empty() {
            return None;
        }
        self.snapshot
            .runs
            .iter()
            .filter(|r| {
                r.job.repo == job.repo
                    && r.job.name == job.name
                    && r.job.workflow == job.workflow
                    && r.job.git_ref == job.git_ref
                    && (r.started, r.id) < (run.started, run.id)
            })
            .max_by_key(|r| (r.started, r.id))
    }

    /// Match the same occurrence of repeated step names across runs.
    pub fn window(&self, run: &Run) -> Option<(u32, u32)> {
        let Some(index) = self.step else {
            return Some((0, run.duration_secs));
        };
        let current = self.current_run()?;
        let name = &current.steps.get(index)?.name;
        let ordinal = current.steps[..index]
            .iter()
            .filter(|s| &s.name == name)
            .count();
        let step = run.steps.iter().filter(|s| &s.name == name).nth(ordinal)?;
        Some((
            step.start_secs,
            step.start_secs
                .saturating_add(step.duration_secs)
                .min(run.duration_secs),
        ))
    }

    /// Raw units (percent, bytes, bytes/s) at the original elapsed seconds.
    /// No interpolation or invented samples when measurements are missing.
    pub fn trace(&self, run: &Run) -> Vec<(u32, Option<f64>)> {
        let Some((start, end)) = self.window(run) else {
            return Vec::new();
        };
        run.samples
            .iter()
            .filter(|s| {
                s.elapsed_secs >= start
                    && (s.elapsed_secs < end
                        || (end == run.duration_secs && s.elapsed_secs == end && start < end))
            })
            .map(|s| (s.elapsed_secs, self.metric.value(s)))
            .collect()
    }
}

mod navigation;
pub use navigation::{Action, PAGE_SIZE};
