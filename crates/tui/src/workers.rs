use crate::vt::*;
use runfob_ui::{Summary, Ui, Worker, WorkerState};

fn state(state: WorkerState) -> &'static str {
    match state {
        WorkerState::Offline => "offline",
        WorkerState::Preparing => "preparing",
        WorkerState::Registering => "registering",
        WorkerState::Idle => "idle",
        WorkerState::Running => "busy",
        WorkerState::Draining => "draining",
        WorkerState::Paused => "paused",
        WorkerState::Blocked => "blocked",
        WorkerState::Cleaning => "cleaning",
    }
}

fn bar(ratio: Option<f64>) -> String {
    let Some(value) = ratio.filter(|v| valid(*v)) else {
        return "[????????????????????]".into();
    };
    let filled = (value.min(1.0) * 20.0).round() as usize;
    format!("[{}{}]", "#".repeat(filled), ".".repeat(20 - filled))
}

fn meters(vt: &mut Console<'_>, ui: &Ui) {
    let s = &ui.snapshot.system;
    let cpu = percent(s.cpu_pct);
    let free = bytes(Some(s.available_bytes));
    let down = format!("Down {}", speed(s.rx_bps));
    let up = format!("Up {}", speed(s.tx_bps));
    if vt.w >= 72 {
        let used = s.memory_bytes.saturating_sub(s.available_bytes);
        let ratio = (s.memory_bytes > 0).then(|| used as f64 / s.memory_bytes as f64);
        let ram = format!("{free} free / {}", bytes(Some(s.memory_bytes)));
        let cpus = format!("{cpu} of {} CPUs", s.effective_cpus);
        for (row, label, meter, value, net) in [
            (vt.top, "CPU", bar(s.cpu_pct.map(|v| v / 100.0)), cpus, down),
            (vt.top + 1, "RAM", bar(ratio), ram, up),
        ] {
            vt.pair(row, label, &net, TEXT);
            vt.put(row, 6, 22, &meter, KEY);
            vt.put(row, 30, vt.w - 46, &value, TEXT);
        }
    } else {
        vt.pair(vt.top, &format!("CPU  {cpu}"), &down, TEXT);
        vt.pair(vt.top + 1, &format!("RAM  {free} free"), &up, TEXT);
    }
}

pub fn dashboard(vt: &mut Console<'_>, ui: &Ui) {
    let s = &ui.snapshot;
    let count = |state| s.workers.iter().filter(|w| w.state == state).count();
    let status = format!(
        "{} busy / {} idle / {} draining",
        count(WorkerState::Running),
        count(WorkerState::Idle),
        count(WorkerState::Draining)
    );
    meters(vt, ui);
    let roomy = vt.end - vt.top >= 14;
    let head = vt.top + if roomy { 3 } else { 2 };
    vt.pair(head, "WORKERS", &status, TEXT);
    let mut first = head + 1;
    if roomy {
        vt.rule(first, '-');
        first += 1;
    }
    if vt.w >= 72 {
        row(vt, first, None, false);
        first += 1;
    }
    let bottom = vt.end - if roomy { 4 } else { 1 };
    let room = bottom - first;
    let stride = if !vt.compact && room >= s.workers.len() * 2 {
        2
    } else {
        1
    };
    if s.workers.is_empty() {
        vt.line(first, "No workers registered", KEY);
    }
    for (n, i) in window(s.workers.len(), ui.worker, room / stride).enumerate() {
        row(vt, first + n * stride, Some(&s.workers[i]), ui.worker == i);
    }
    let max = s.auto_capacity.max(s.capacity);
    let requested = if s.paused || s.stopping {
        0
    } else if s.settings.workers == 0 {
        max
    } else {
        s.settings.workers
    };
    let reason = name(&s.limit_reason, vt.w);
    vt.field(
        bottom,
        "Capacity",
        &format!("{requested} requested / {max} max / {reason}"),
    );
    if roomy {
        let stats = Summary::from_runs(s.runs.iter().filter(|r| r.boot_id == s.boot_id));
        let rate = stats.rate.map_or_else(|| "-".into(), |r| format!("{r}%"));
        let history = if stats.total == 0 {
            "No completed jobs".into()
        } else {
            let runs = if stats.total == 1 { "run" } else { "runs" };
            format!(
                "{} {runs} / {rate} passed / {} median",
                stats.total,
                duration(stats.median.into())
            )
        };
        vt.field(bottom + 1, "This boot", &history);
        vt.field(bottom + 2, "Toolkits", &list(&s.tools, vt.w));
        vt.field(bottom + 3, "Sound", toggle(s.settings.sound));
    }
}

fn row(vt: &mut Console<'_>, y: usize, worker: Option<&Worker>, focus: bool) {
    let Some(w) = worker else {
        vt.put(y, 3, 10, "ID", LABEL);
        vt.put(y, 14, 12, "State", LABEL);
        vt.put(y, 27, 8, "Job", LABEL);
        vt.put(y, vt.w - 26, 6, "CPU", LABEL);
        vt.put(y, vt.w - 19, 9, "Memory", LABEL);
        vt.put(y, vt.w - 8, 8, "Time", LABEL);
        return;
    };
    let title = w.job.as_ref().map_or_else(
        || {
            if w.state == WorkerState::Idle {
                "Waiting for a job"
            } else {
                "-"
            }
            .into()
        },
        |job| name(&job.name, vt.w),
    );
    let elapsed = if w.job.is_some() || w.elapsed_secs != 0 {
        duration(w.elapsed_secs.into())
    } else {
        "--:--".into()
    };
    if vt.w >= 72 {
        vt.put(y, 3, 10, &format!("worker-{:02}", w.slot), TEXT);
        vt.put(y, 14, 12, state(w.state), TEXT);
        vt.put(y, 27, vt.w - 54, &title, TEXT);
        vt.put(y, vt.w - 26, 6, &percent(w.cpu_pct), TEXT);
        vt.put(y, vt.w - 19, 10, &bytes(w.memory_bytes), TEXT);
        vt.put(y, vt.w - 8, 8, &elapsed, TEXT);
    } else {
        vt.put(y, 2, 3, &format!("{:02}", w.slot), TEXT);
        vt.put(y, 6, 11, state(w.state), TEXT);
        vt.put(y, 18, vt.w - 25, &title, TEXT);
        vt.put(y, vt.w - 6, 6, &elapsed, TEXT);
    }
    if focus {
        vt.select(y);
    }
}

pub fn detail(vt: &mut Console<'_>, ui: &Ui) {
    let Some(w) = ui.current_worker() else {
        vt.line(vt.top, "Worker no longer present", KEY);
        return;
    };
    vt.pair(
        vt.top,
        &format!("worker-{:02} / {}", w.slot, state(w.state)),
        &format!("Elapsed {}", duration(w.elapsed_secs.into())),
        KEY,
    );
    let mut y = vt.top + 1;
    if !vt.compact {
        vt.rule(y, '-');
        y += 1;
    }
    vt.field(y, "Status", &name(&w.note, vt.w));
    vt.field(
        y + 1,
        "CPU",
        &format!("{} (100% = one CPU)", percent(w.cpu_pct)),
    );
    vt.field(y + 2, "Memory", &bytes(w.memory_bytes));
    if let Some(job) = &w.job {
        for (n, (label, val)) in [
            ("Job", &job.name),
            ("Workflow", &job.workflow),
            ("Ref", &job.git_ref),
            ("Commit", &job.commit),
            ("Repo", &job.repo),
        ]
        .into_iter()
        .enumerate()
        {
            vt.field(y + 3 + n, label, &name(val, vt.w));
        }
        let run = match (job.run_id, job.attempt) {
            (0, _) => "unavailable".into(),
            (id, 0) => format!("#{id}"),
            (id, n) => format!("#{id} / attempt {n}"),
        };
        vt.field(y + 8, "Run", &run);
    }
    vt.field(y + 9, "Scratch", &bytes(w.scratch_bytes));
    vt.field(
        y + 10,
        "Network",
        &format!("{} down / {} up", bytes(w.rx_bytes), bytes(w.tx_bytes)),
    );
    vt.field(y + 11, "Runner", &name(&w.runner_name, vt.w));
    if w.state == WorkerState::Draining && y + 12 < vt.end {
        vt.line(y + 12, "Stops when the active job finishes.", KEY);
    }
}
