use crate::vt::*;
use ratatui::style::Color;
use runfob_ui::{Metric, Outcome, Run, Summary, Ui};

fn result(outcome: Outcome) -> (&'static str, Color) {
    match outcome {
        Outcome::Unknown => ("unknown", LABEL),
        Outcome::Passed => ("passed", GOOD),
        Outcome::Failed => ("failed", BAD),
        Outcome::Canceled => ("canceled", KEY),
        Outcome::Skipped => ("skipped", TEXT),
    }
}

/// A '?' is a gap and a '.' a measured zero. Paired plots share the same scale.
fn spark(values: &[Option<f64>], high: f64) -> String {
    const LEVELS: &[u8] = b".:-=+*#@";
    values
        .iter()
        .map(|v| match v {
            None => '?',
            Some(value) => {
                let frac = if high > 0.0 { value / high } else { 0.0 };
                LEVELS[(frac * (LEVELS.len() - 1) as f64).round() as usize] as char
            }
        })
        .collect()
}

fn trend(vt: &mut Console<'_>, y: usize, runs: &[&Run], peak: bool) {
    let count = runs.len().min(vt.w - 30);
    let values: Vec<_> = runs
        .iter()
        .take(count)
        .rev()
        .map(|r| {
            if peak {
                r.peak_memory_bytes.map(|n| n as f64)
            } else {
                Some(f64::from(r.duration_secs))
            }
        })
        .collect();
    let max = values.iter().flatten().copied().fold(0.0, f64::max);
    let label = if peak { "Peak RAM" } else { "Duration" };
    vt.line(
        y,
        &format!("{label}  [{}]  newest >  ? gap", spark(&values, max)),
        KEY,
    );
}

pub fn runs(vt: &mut Console<'_>, ui: &Ui) {
    let scoped = ui.scoped();
    let totals = Summary::from_runs(scoped.iter().copied());
    let rows = ui.runs();
    let y = vt.top;
    let rate = totals.rate.map_or_else(|| "-".into(), |r| format!("{r}%"));
    let jobs = if totals.total == 1 { "job" } else { "jobs" };
    let median = if totals.total == 0 {
        "-".into()
    } else {
        duration(totals.median.into())
    };
    let wide = vt.w >= 70;
    let roomy = vt.end - y >= 12;
    vt.pair(
        y,
        &format!("RUNS / {}", ui.period.label()),
        &format!("{} {jobs} / {rate} passed", totals.total),
        KEY,
    );
    let counts = if wide {
        format!(
            "{} passed / {} failed / {} canceled / {} skipped / {} unknown",
            totals.passed, totals.failed, totals.canceled, totals.skipped, totals.unknown
        )
    } else {
        format!(
            "{} ok {} fail {} cancel {} skip {} unknown",
            totals.passed, totals.failed, totals.canceled, totals.skipped, totals.unknown
        )
    };
    vt.line(y + 1, &counts, TEXT);
    vt.pair(
        y + 2,
        &format!("{median} median / {} total", duration(totals.seconds)),
        &format!("{} shown", rows.len()),
        LABEL,
    );
    let filter = ui.outcome.map_or("all", |o| result(o).0);
    let slot = ui.slot.map_or_else(|| "all".into(), |s| format!("{s:02}"));
    let mut first = y + 3;
    if roomy && !scoped.is_empty() {
        trend(vt, first, &scoped, ui.peak);
        first += 1;
    }
    vt.pair(
        first,
        &format!("Slot {slot} / Result {filter}"),
        ui.order.label(),
        LABEL,
    );
    first += 1;
    if roomy {
        vt.rule(first, '-');
        first += 1;
        if wide {
            run_row(vt, first, None, false);
            first += 1;
        }
    }
    if rows.is_empty() {
        vt.line(first, "No completed jobs match these filters.", KEY);
        return;
    }
    let room = vt.end - first;
    let stride = if !vt.compact && room >= 10 { 2 } else { 1 };
    for (n, i) in window(rows.len(), ui.selected, room / stride).enumerate() {
        run_row(vt, first + n * stride, Some(rows[i]), ui.selected == i);
    }
}

fn run_row(vt: &mut Console<'_>, y: usize, run: Option<&Run>, focus: bool) {
    let (a, b, c, d, e, f, color) = match run {
        Some(r) => {
            let (label, color) = result(r.outcome);
            (
                format!("#{}", r.id),
                label,
                name(&r.job.name, vt.w),
                format!("{:02}", r.slot),
                clock(r.started),
                duration(r.duration_secs.into()),
                color,
            )
        }
        None => (
            "Run".into(),
            "Result",
            "Job".into(),
            "Slot".into(),
            "UTC".into(),
            "Time".into(),
            LABEL,
        ),
    };
    let base = if run.is_none() { LABEL } else { TEXT };
    if vt.w >= 70 {
        vt.put(y, 3, 12, &a, base);
        vt.put(y, 16, 9, b, color);
        vt.put(y, 26, vt.w - 52, &c, base);
        vt.put(y, vt.w - 25, 5, &d, base);
        vt.put(y, vt.w - 19, 9, &e, base);
        vt.put(y, vt.w - 8, 8, &f, base);
    } else {
        vt.put(y, 2, 7, &a, base);
        vt.put(y, 10, 8, b, color);
        vt.put(y, 19, vt.w - 26, &c, base);
        vt.put(y, vt.w - 6, 6, &f, base);
    }
    if focus {
        vt.select(y);
    }
}

fn bins(ui: &Ui, run: &Run, width: usize) -> Vec<Option<f64>> {
    let mut slots: Vec<Option<f64>> = vec![None; width];
    if let Some((start, end)) = ui.window(run) {
        let span = u64::from(end.saturating_sub(start).max(1));
        for (t, value) in ui.trace(run) {
            if let Some(v) = value.filter(|v| valid(*v)) {
                let col = u64::from(t - start) * width as u64 / span;
                let slot = &mut slots[(col as usize).min(width - 1)];
                *slot = Some(slot.unwrap_or(0.0).max(v));
            }
        }
    }
    slots
}

fn plots(vt: &mut Console<'_>, ui: &Ui, run: &Run, y: usize) -> usize {
    let other = ui.compare.then(|| ui.previous()).flatten();
    // At one sample per second a wider axis would invent empty bins on
    // short jobs. Both plots use the same normalized time axis.
    let width = [Some(run), other]
        .into_iter()
        .flatten()
        .filter_map(|r| ui.window(r))
        .fold(vt.w - 13, |n, (start, end)| {
            n.min(end.saturating_sub(start) as usize)
        })
        .max(1);
    let now = bins(ui, run, width);
    let old = other.map(|r| bins(ui, r, width)).unwrap_or_default();
    let high = now.iter().chain(&old).flatten().copied().reduce(f64::max);
    let max = match ui.metric {
        Metric::Cpu => percent(high),
        Metric::Memory => bytes(high.map(|v| v as u64)),
        Metric::Received | Metric::Sent => speed(high.map(|v| v as u64)),
    };
    let range = if ui.compare {
        "0-100% duration"
    } else {
        "time"
    };
    vt.pair(
        y,
        &format!("{} / max {max}", ui.metric.label()),
        &format!("{range} / ? gap"),
        LABEL,
    );
    if now.iter().any(Option::is_some) {
        vt.line(
            y + 1,
            &format!("Current   [{}]", spark(&now, high.unwrap_or_default())),
            KEY,
        );
    } else {
        vt.line(y + 1, "Current   [no samples]", KEY);
    }
    if !ui.compare {
        return y + 2;
    }
    match other {
        None => vt.line(y + 2, "No previous run for this job and ref.", TEXT),
        Some(r) if ui.window(r).is_none() => vt.line(y + 2, "Previous run lacks this step.", TEXT),
        Some(_) if old.iter().all(Option::is_none) => {
            vt.line(y + 2, "Previous  [no samples]", TEXT)
        }
        Some(r) => vt.line(
            y + 2,
            &format!(
                "{:<10}[{}]",
                name(&format!("#{}", r.id), 9),
                spark(&old, high.unwrap_or_default())
            ),
            TEXT,
        ),
    }
    y + 3
}

pub fn report(vt: &mut Console<'_>, ui: &Ui) {
    let Some(run) = ui.current_run() else {
        vt.line(vt.top, "Run no longer available", KEY);
        return;
    };
    let y = vt.top;
    let (label, color) = result(run.outcome);
    vt.pair(
        y,
        &format!("#{} / {}", run.id, name(&run.job.name, vt.w)),
        &format!("{label} / {}", duration(run.duration_secs.into())),
        color,
    );
    let mut next = y + 1;
    if vt.end - y >= 12 {
        let job = &run.job;
        vt.field(
            y + 1,
            "Workflow",
            &format!(
                "{} / {} / {}",
                name(&job.workflow, 22),
                name(&job.git_ref, 24),
                name(&job.commit, 10)
            ),
        );
        vt.field(
            y + 2,
            "Started",
            &format!(
                "{} UTC / worker-{:02} / {}",
                clock(run.started),
                run.slot,
                name(&job.repo, vt.w)
            ),
        );
        vt.field(
            y + 3,
            "Usage",
            &format!(
                "{} CPU mean / {} peak RAM",
                percent(run.avg_cpu_pct),
                bytes(run.peak_memory_bytes)
            ),
        );
        vt.field(
            y + 4,
            "Network",
            &format!("{} down / {} up", bytes(run.rx_bytes), bytes(run.tx_bytes)),
        );
        next += 4;
        if ui.compare
            && let Some(previous) = ui.previous()
        {
            vt.field(
                next,
                "Previous",
                &format!(
                    "#{} / {} / {} / {} peak RAM",
                    previous.id,
                    result(previous.outcome).0,
                    duration(previous.duration_secs.into()),
                    bytes(previous.peak_memory_bytes)
                ),
            );
            next += 1;
        }
    }
    next = plots(vt, ui, run, next);
    vt.line(next, "   Whole job", LABEL);
    vt.put(next, vt.w - 19, 9, "Result", LABEL);
    vt.put(next, vt.w - 8, 8, "Time", LABEL);
    if ui.step.is_none() {
        vt.select(next);
    }
    next += 1;
    if run.steps.is_empty() {
        vt.line(next, "Step timings unavailable", TEXT);
        return;
    }
    for (n, i) in window(run.steps.len(), ui.step.unwrap_or(0), vt.end - next).enumerate() {
        let step = &run.steps[i];
        let (state, color) = result(step.outcome);
        let row = next + n;
        vt.put(row, 3, vt.w - 23, &name(&step.name, vt.w), TEXT);
        vt.put(row, vt.w - 19, 9, state, color);
        vt.put(row, vt.w - 8, 8, &duration(step.duration_secs.into()), TEXT);
        if ui.step == Some(i) {
            vt.select(row);
        }
    }
}
