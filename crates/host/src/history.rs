//! Turn cumulative kernel counters into bounded, time-indexed run summaries.
use runfob_core::{Job, MAX_SAMPLES, MAX_STEPS, Run, Sample, Worker, display_text};
use runfob_github::JobReport;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    #[default]
    Waiting,
    Listening,
    Busy,
    Finished,
    Failed,
}

#[derive(Clone, Default, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reading {
    pub state: Phase,
    pub job: Option<Job>,
    pub cpu_usec: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub scratch_bytes: Option<u64>,
    pub rx_bytes: Option<u64>,
    pub tx_bytes: Option<u64>,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Recorder {
    last: Option<(u64, Reading)>,
    started: Option<u64>,
    run: Run,
    cpu_time: u64,
    cpu_budget: u64,
    interval: u32,
}

fn delta(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    b?.checked_sub(a?)
}

fn increment(total: &mut Option<u64>, value: Option<u64>) {
    if let Some(v) = value {
        *total = Some(total.unwrap_or_default().saturating_add(v));
    }
}

fn fraction(usage: u64, budget: u64) -> Option<f64> {
    (budget != 0).then(|| (100.0 * usage as f64 / budget as f64).min(100.0))
}

fn safe_job(mut job: Job) -> Job {
    for s in [
        &mut job.repo,
        &mut job.name,
        &mut job.workflow,
        &mut job.git_ref,
        &mut job.commit,
    ] {
        *s = display_text(s, 192);
    }
    job
}

impl Recorder {
    pub fn busy(&self) -> bool {
        self.started.is_some()
    }

    /// `now` is monotonic milliseconds. `wall` is only used for calendar time.
    pub fn record(&mut self, w: &mut Worker, reading: Reading, now: u64, wall: u64) {
        let r = &reading;
        let (last_ms, previous) = self
            .last
            .as_ref()
            .map(|(ms, reading)| (*ms, reading))
            .unwrap_or((now, r));
        let elapsed = now.saturating_sub(last_ms);
        let budget = elapsed.saturating_mul(2_000); // Two CPU cores per slot, in µs.
        let used = delta(previous.cpu_usec, r.cpu_usec);
        w.cpu_pct = used.and_then(|us| fraction(us, budget));
        w.memory_bytes = r.memory_bytes;
        w.scratch_bytes = r.scratch_bytes;
        if let Some(job) = &r.job {
            w.job = Some(safe_job(job.clone()));
        }
        let start = !self.busy() && (r.job.is_some() || r.state == Phase::Busy);
        if start {
            self.started = Some(now);
            self.run.started = wall;
            self.run.id = w.runner_id;
            self.run.slot = w.slot;
            self.interval = 2;
        }
        if let Some(began) = self.started {
            let time = ((now - began) / 1000).min(u64::from(u32::MAX)) as u32;
            self.run.duration_secs = time;
            w.elapsed_secs = time;
            self.run.peak_memory_bytes = self.run.peak_memory_bytes.max(r.memory_bytes);
            let mut sample = Sample {
                elapsed_secs: time,
                memory_bytes: r.memory_bytes,
                ..Sample::default()
            };
            // The interval ending at the first job observation includes idle listener traffic.
            if !start && elapsed > 0 {
                let rx = delta(previous.rx_bytes, r.rx_bytes);
                let tx = delta(previous.tx_bytes, r.tx_bytes);
                increment(&mut w.rx_bytes, rx);
                increment(&mut w.tx_bytes, tx);
                self.run.rx_bytes = w.rx_bytes;
                self.run.tx_bytes = w.tx_bytes;
                sample.cpu_pct = w.cpu_pct;
                sample.rx_bps = rx.map(|v| v.saturating_mul(1000) / elapsed);
                sample.tx_bps = tx.map(|v| v.saturating_mul(1000) / elapsed);
                if let Some(us) = used {
                    self.cpu_time = self.cpu_time.saturating_add(us);
                    self.cpu_budget = self.cpu_budget.saturating_add(budget);
                    self.run.avg_cpu_pct = fraction(self.cpu_time, self.cpu_budget);
                }
            }
            let samples = &mut self.run.samples;
            if samples
                .last()
                .is_none_or(|s| time.saturating_sub(s.elapsed_secs) >= self.interval)
            {
                if samples.len() == MAX_SAMPLES {
                    *samples = std::mem::take(samples).into_iter().step_by(2).collect();
                    self.interval = self.interval.saturating_mul(2);
                }
                samples.push(sample);
            }
            self.run.job = w.job.clone().unwrap_or_default();
        }
        self.last = Some((now, reading));
    }

    pub fn finish(mut self, boot: &str) -> Option<Run> {
        self.started?;
        self.run.boot_id = boot.to_string();
        Some(self.run)
    }
}

/// A normal listener exit is not proof that the job passed.
pub(crate) fn enrich(run: &mut Run, report: JobReport) {
    run.job = safe_job(report.job);
    if report.completed {
        run.outcome = report.outcome;
    }
    run.steps = report
        .steps
        .into_iter()
        .take(MAX_STEPS)
        .map(|mut step| {
            step.name = display_text(&step.name, 192);
            step
        })
        .collect();
}
