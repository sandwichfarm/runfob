use crate::Settings;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BootMode {
    #[default]
    Usb,
    Safe,
    Ram,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    #[default]
    Offline,
    Preparing,
    Registering,
    Idle,
    Running,
    Draining,
    Paused,
    Blocked,
    Cleaning,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    Unknown,
    Passed,
    Failed,
    Canceled,
    Skipped,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub name: String,
    pub start_secs: u32,
    pub duration_secs: u32,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sample {
    pub elapsed_secs: u32,
    pub cpu_pct: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub rx_bps: Option<u64>,
    pub tx_bps: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Job {
    pub repo: String,
    pub run_id: u64,
    pub attempt: u32,
    pub job_id: u64,
    pub name: String,
    pub workflow: String,
    pub git_ref: String,
    pub commit: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Run {
    pub id: u64,
    pub boot_id: String,
    pub slot: u8,
    pub job: Job,
    pub started: u64,
    pub duration_secs: u32,
    pub outcome: Outcome,
    pub avg_cpu_pct: Option<f64>,
    pub peak_memory_bytes: Option<u64>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub steps: Vec<Step>,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Worker {
    pub slot: u8,
    pub state: WorkerState,
    pub runner_id: u64,
    pub runner_name: String,
    pub job: Option<Job>,
    pub elapsed_secs: u32,
    pub cpu_pct: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub scratch_bytes: Option<u64>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct System {
    pub model: String,
    pub effective_cpus: f64,
    pub cpu_pct: Option<f64>,
    pub memory_bytes: u64,
    pub available_bytes: u64,
    pub memory_pressure: bool,
    pub scratch_bytes: u64,
    pub scratch_free_bytes: u64,
    pub interface: String,
    pub address: String,
    pub gateway: String,
    pub rx_bps: Option<u64>,
    pub tx_bps: Option<u64>,
    pub uptime_secs: u64,
    pub samples: Vec<Sample>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Snapshot {
    pub boot_id: String,
    pub mode: BootMode,
    pub detached: bool,
    pub target: String,
    pub online: bool,
    pub paused: bool,
    pub stopping: bool,
    pub capacity: u8,
    pub auto_capacity: u8,
    pub limit_reason: String,
    pub settings: Settings,
    pub tools: Vec<String>,
    pub labels: Vec<String>,
    pub system: System,
    pub workers: Vec<Worker>,
    pub runs: Vec<Run>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Status,
    Pause { paused: bool },
    Apply { settings: Settings },
    Save,
    Shutdown { force: bool },
    Retry,
}

/// Limit untrusted labels by UTF-8 bytes before showing them on a terminal.
/// Remove control and directional override characters even when they fit.
pub fn display_text(value: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_control()
            || matches!(ch, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            continue;
        }
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        out.push(ch);
    }
    out
}

impl Run {
    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        ensure!(
            (1..=crate::MAX_WORKERS).contains(&self.slot),
            "Invalid run slot"
        );
        ensure!(
            self.steps.len() <= crate::MAX_STEPS && self.samples.len() <= crate::MAX_SAMPLES,
            "Run detail limit exceeded"
        );
        let job = &self.job;
        for value in [
            &self.boot_id,
            &job.repo,
            &job.workflow,
            &job.name,
            &job.git_ref,
            &job.commit,
        ]
        .into_iter()
        .chain(self.steps.iter().map(|s| &s.name))
        {
            ensure!(display_text(value, 192) == *value, "Invalid run text");
        }
        for pct in std::iter::once(self.avg_cpu_pct)
            .chain(self.samples.iter().map(|s| s.cpu_pct))
            .flatten()
        {
            ensure!((0.0..=100.0).contains(&pct), "Invalid CPU measurement");
        }
        ensure!(
            self.samples
                .windows(2)
                .all(|s| s[0].elapsed_secs < s[1].elapsed_secs),
            "Invalid sample order"
        );
        Ok(())
    }
}
