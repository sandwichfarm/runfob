use super::{
    chart::{Trace, peak},
    icons::Icon,
    scene::*,
    typeface::*,
    widgets::*,
};
use runfob_ui::{Metric, Snapshot, Summary, System, Ui, Worker, WorkerState};

const AVATARS: [[u16; 8]; 3] = [
    [
        0b010000010,
        0b001111100,
        0b011111110,
        0b110111011,
        0b111111111,
        0b001111100,
        0b010000010,
        0b110000011,
    ],
    [
        0b001101100,
        0b001111100,
        0b011111110,
        0b101101101,
        0b111111111,
        0b011111110,
        0b010000010,
        0b001000100,
    ],
    [
        0b000010000,
        0b001111100,
        0b011111110,
        0b010010010,
        0b011111110,
        0b000111000,
        0b001101100,
        0b011000110,
    ],
];

fn rate(bytes: Option<u64>, unit: f64) -> String {
    bytes.map_or_else(
        || NA.to_owned(),
        |v| {
            let n = v as f64 / unit;
            if n >= 100. || unit == 1. {
                format!("{n:.0}")
            } else if v > 0 && n < 0.05 {
                "<0.1".into()
            } else {
                format!("{n:.1}")
            }
        },
    )
}

fn units(system: &System) -> (f64, &'static str) {
    match system.rx_bps.max(system.tx_bps) {
        Some(1_000_000_000..) => (1e9, "GB/s"),
        Some(1..=999) => (1., "B/s"),
        Some(1000..=999_999) => (1e3, "kB/s"),
        _ => (1e6, "MB/s"),
    }
}

pub(crate) fn worker_name(worker: &Worker) -> &str {
    if let Some(job) = &worker.job {
        return fallback(&job.name, "Job in progress");
    }
    use WorkerState::*;
    match worker.state {
        Running | Draining => "Job in progress",
        Idle => "Waiting for a job",
        Paused => "Intake paused",
        Blocked => "Worker unavailable",
        Offline => "Worker offline",
        Preparing => "Preparing workspace",
        Cleaning => "Clearing workspace",
        Registering => "Connecting to GitHub",
    }
}

fn totals(s: &Snapshot) -> String {
    use WorkerState::*;
    let count = |state| s.workers.iter().filter(|w| w.state == state).count();
    let mut parts = vec![
        format!("{} running", count(Running)),
        format!("{} idle", count(Idle)),
    ];
    for state in [Draining, Paused, Blocked] {
        let n = count(state);
        if n > 0 {
            parts.push(format!("{} {}", n, status(state).0.to_lowercase()));
        }
    }
    parts.join(" · ")
}

// The limiting resource describes the boot ceiling even when slots are
// available. It cannot explain an empty table on a paused or offline host.
fn empty_workers(ui: &Ui) -> (&'static str, &'static str) {
    let s = &ui.snapshot;
    if s.stopping {
        (
            "Shutting down",
            "runfob will clear temporary workspaces and power off.",
        )
    } else if s.paused {
        (
            "Intake paused",
            key(
                ui,
                "Press P to resume taking jobs.",
                "Press Start and select Resume intake.",
            ),
        )
    } else if !s.online && (s.system.address.is_empty() || s.system.gateway.is_empty()) {
        (
            "Waiting for a network connection",
            "Connect Ethernet or check Wi-Fi. Workers will start automatically.",
        )
    } else if s.system.memory_pressure {
        (
            "Waiting for free memory",
            "Workers will resume automatically when memory pressure drops.",
        )
    } else if s.capacity == 0 && !matches!(s.limit_reason.as_str(), "" | "checking host") {
        (
            "Not enough resources for a worker",
            "Open Settings and select System & network to review host limits.",
        )
    } else if !s.online && s.capacity > 0 {
        (
            "Waiting for GitHub",
            key(
                ui,
                "If the connection stalls, press X to retry.",
                "If the connection stalls, press Start and select Retry connection.",
            ),
        )
    } else {
        (
            "Preparing workers",
            "Workers will appear here automatically. Open Settings to review the worker limit.",
        )
    }
}

impl Scene {
    pub fn workers(&mut self, ui: &Ui) {
        let s = &ui.snapshot;
        let extra = self.height - 685.;
        let title_top = TOP + 159. + (extra * 0.33).min(43.);
        let table_top = title_top + 103. + extra * 0.11;
        let session = self.height - FOOT - 60. - extra * 0.11;
        let available = session - table_top;
        let compact = s.settings.compact;
        let limit = (available / if compact { 51. } else { 65. }).floor() as usize;
        let n = s.workers.len();
        let start = ui.worker.min(n.saturating_sub(1)).saturating_sub(limit - 1);
        let end = (start + limit).min(n);
        self.vitals(&s.system, title_top, s.settings.reduce_motion);
        self.worker_heads(ui, title_top, table_top, start, end);
        let rows = if compact { limit } else { n.clamp(3, limit) };
        let row_h = available / rows as f32;
        for i in start..end {
            self.worker(
                &s.workers[i],
                &s.target,
                ui.worker == i,
                table_top + (i - start) as f32 * row_h,
                row_h,
            );
        }
        if n < rows {
            let top = table_top + n as f32 * row_h;
            self.band(top, session, BG);
            if n == 0 {
                let center = table_top + available / 2.;
                let (heading, hint) = empty_workers(ui);
                self.center([W / 2., center - 17.], 880., title(24), TEXT, heading);
                self.center([W / 2., center + 16.], 880., body(17), SUB, hint);
            } else if let Some(worker) = ui.current_worker() {
                self.slot_summary(worker, s, top, session);
            }
        }
        self.session(s, session);
    }

    /// One- and two-slot hosts have room below the table for the selected
    /// worker's additional counters without hiding the other workers.
    fn slot_summary(&mut self, w: &Worker, s: &Snapshot, top: f32, bottom: f32) {
        let tall = bottom - top >= 104.;
        let y = (top + bottom) * 0.5;
        let offset = if tall { 17. } else { 11. };
        self.rect([0., top, W, 1.], LINE);
        self.text(
            [LEFT, y - offset],
            label(15),
            TEXT,
            format!("Worker {:02}", w.slot),
        );
        self.fit(
            [LEFT, y + offset],
            172.,
            body(14),
            SUB,
            fallback(&w.runner_name, status(w.state).0),
        );
        let stats = Summary::from_runs(
            s.runs
                .iter()
                .filter(|r| r.boot_id == s.boot_id && w.slot == r.slot),
        );
        let history = if let Some(rate) = stats.rate {
            format!("{} · {rate}% passed", stats.total)
        } else {
            "No jobs yet".to_owned()
        };
        for (x, icon, ink, label_text, value) in [
            (
                250.,
                Icon::Folder,
                LILAC,
                "Workspace",
                memory(w.scratch_bytes),
            ),
            (458., Icon::Down, MINT, "Received", transfer(w.rx_bytes)),
            (666., Icon::Up, BLUE, "Sent", transfer(w.tx_bytes)),
            (875., Icon::History, GOLD, "Runs this boot", history),
        ] {
            self.rect([x - 25., y - 18., 1., 36.], LINE);
            self.icon(icon, [x + 8., y - offset], 16., ink);
            self.text([x + 23., y - offset], body(14), SUB, label_text);
            self.fit(
                [x, y + offset],
                if x > 800. { 270. } else { 173. },
                if tall { display(23) } else { mono(14) },
                PAPER,
                value,
            );
        }
    }

    fn vitals(&mut self, sys: &System, bottom: f32, still: bool) {
        self.band(TOP, bottom, SURFACE);
        self.rect([0., bottom - 1., W, 1.], LINE);
        for x in [292., 580., 919.] {
            self.rect([x, TOP, 1., bottom - TOP], LINE);
        }
        let ram = if sys.memory_pressure { SALMON } else { GOLD };
        for (x, icon, ink, s) in [
            (29., Icon::Cpu, ORANGE, "CPU load"),
            (
                322.,
                Icon::Ram,
                ram,
                if sys.memory_pressure {
                    "Memory pressure"
                } else {
                    "Memory"
                },
            ),
            (611., Icon::Network, MINT, "Network"),
            (949., Icon::Folder, LILAC, "Workspaces"),
        ] {
            self.icon(icon, [x + 9., TOP + 30.], 18., ink);
            self.text([x + 27., TOP + 30.], label(15), 0xcecec7, s);
        }
        let y = TOP + 64.;
        let current = percent(sys.cpu_pct);
        let w = self.fit(
            [29., y],
            95.,
            display(36),
            TEXT,
            current.trim_end_matches('%'),
        );
        if current.ends_with('%') {
            self.text([33. + w, y - 8.], display(23), SUB, "%");
        }
        if sys.effective_cpus.is_finite() && sys.effective_cpus > 0. {
            let cpus = sys.effective_cpus;
            let name = if cpus.fract() == 0. {
                format!("{cpus} cores")
            } else {
                format!("{cpus:.1} cores")
            };
            self.right([263., y], 114., mono(13), MUTED, name);
        }
        let graph_y = TOP + 98.;
        let graph_h = bottom - graph_y - 22.;
        let trace = |metric: Metric| -> Trace {
            sys.samples
                .iter()
                .map(|s| (s.elapsed_secs, metric.value(s)))
                .collect()
        };
        let window = (
            sys.samples.first().map_or(0, |s| s.elapsed_secs),
            sys.samples.last().map_or(0, |s| s.elapsed_secs),
        );
        let cpu = [29., graph_y, 234., graph_h];
        let load = trace(Metric::Cpu);
        if still {
            self.fit(
                [29., graph_y + graph_h * 0.5],
                234.,
                mono(13),
                SUB,
                format!("Recent peak  {}", percent(peak(&load))),
            );
        } else {
            self.grid(cpu, 3);
            self.trace(
                cpu,
                &load,
                window,
                100.,
                ORANGE,
                Curve::Fill(graph_y + graph_h),
            );
        }

        let used = sys.memory_bytes.saturating_sub(sys.available_bytes);
        let frac = self.capacity([322., y], 230., used, sys.memory_bytes);
        for i in 0..40 {
            self.round(
                [322. + i as f32 * 5.8, graph_y + 4., 3.2, graph_h - 7.],
                1.,
                if i < (frac * 40.).round() as usize {
                    ram
                } else {
                    0x454540
                },
            );
        }

        let (divisor, suffix) = units(sys);
        let down = rate(sys.rx_bps, divisor);
        let up = rate(sys.tx_bps, divisor);
        let size = if down.len() + up.len() > 8 { 28 } else { 32 };
        self.icon(Icon::Down, [619., y], 22., MINT);
        let w = self.fit([633., y], 100., display(size), TEXT, down);
        self.icon(Icon::Up, [658. + w, y], 22., BLUE);
        let w2 = self.fit([672. + w, y], 100., display(size), TEXT, up);
        self.fit(
            [680. + w + w2, y - 8.],
            210. - w - w2,
            display(18),
            SUB,
            suffix,
        );
        let net = [611., graph_y, 279., graph_h];
        let (rx, tx) = (trace(Metric::Received), trace(Metric::Sent));
        if still {
            let down = rate(peak(&rx).map(|p| p as u64), divisor);
            let up = rate(peak(&tx).map(|p| p as u64), divisor);
            self.fit(
                [611., graph_y + graph_h * 0.5],
                279.,
                mono(13),
                SUB,
                format!("Peak  ↓ {down}  ↑ {up} {suffix}"),
            );
        } else {
            self.grid(net, 3);
            let scale = peak(&rx).unwrap_or(0.).max(peak(&tx).unwrap_or(0.)) * 1.16;
            self.trace(net, &rx, window, scale, MINT, Curve::Line);
            self.trace(net, &tx, window, scale, BLUE, Curve::Line);
        }

        let used = sys.scratch_bytes.saturating_sub(sys.scratch_free_bytes);
        let frac = self.capacity([949., y], 212., used, sys.scratch_bytes);
        self.meter([949., graph_y + 4., 212., 8.], frac, LILAC);
        let free = if sys.scratch_bytes > 0 {
            format!("{} GiB free", gib(sys.scratch_free_bytes))
        } else {
            "Unavailable".into()
        };
        self.fit([949., bottom - 32.], 212., mono(13), SUB, free);
    }

    fn capacity(&mut self, [x, y]: Pos, width: f32, used: u64, total: u64) -> f32 {
        if total == 0 {
            self.text([x, y], display(36), TEXT, NA);
            return 0.;
        }
        let used_s = gib(used);
        let total_s = format!("/ {} GiB", gib(total));
        let crowded = display(36).width(&used_s) + display(23).width(&total_s) > width - 5.;
        let big = display(if crowded { 28 } else { 36 });
        let small = display(if crowded { 18 } else { 23 });
        let w = self.fit([x, y], width * 0.52, big, TEXT, used_s);
        self.fit([x + w + 5., y - 8.], width - w - 5., small, SUB, total_s);
        used as f32 / total as f32
    }

    fn worker_heads(&mut self, ui: &Ui, top: f32, bottom: f32, start: usize, end: usize) {
        let s = &ui.snapshot;
        self.band(top, bottom, BG);
        let y = top + (bottom - top - 25.) / 2.;
        self.text([LEFT, y], title(26), TEXT, "Workers");
        let w = self.fit([150., y], 480., body(15), SUB, totals(s));
        if end - start < s.workers.len() {
            self.text(
                [170. + w, y],
                mono(13),
                MUTED,
                format!("{}–{} of {}", start + 1, end, s.workers.len()),
            );
        }
        if !ui.gamepad {
            let more = 6. * f32::from(self.text_boost);
            self.frame([994. - more, y - 19., 160. + more, 38.], 6., 0x4b4b46, BG);
            self.icon(
                if s.paused { Icon::Play } else { Icon::Pause },
                [1013. - more, y],
                15.,
                TEXT,
            );
            self.text(
                [1030. - more, y],
                label(14),
                TEXT,
                if s.paused { "Resume" } else { "Pause intake" },
            );
            self.keycap([1121., y], "P");
        } else {
            self.right(
                [RIGHT, y],
                325.,
                body(15),
                SUB,
                "Press Start to manage intake",
            );
        }
        for (x, s) in [
            (36., "SLOT"),
            (156., "JOB"),
            (500., "STATUS"),
            (676., "CPU"),
            (852., "MEMORY"),
            (1005., "ELAPSED"),
        ] {
            self.text([x, bottom - 20.], mono(12), MUTED, s);
        }
    }

    fn worker(&mut self, w: &Worker, target: &str, active: bool, top: f32, h: f32) {
        self.band(top, top + h, BG);
        if active {
            self.selected(top, h);
        } else {
            self.rect([0., top, W, 1.], 0x343430);
        }
        let y = top + h / 2.;
        let (state, ink) = status(w.state);
        let busy = matches!(w.state, WorkerState::Running | WorkerState::Draining);
        let value = if busy { PAPER } else { SUB };
        let avatar = w.slot.saturating_sub(1) as usize % 3;
        let color = if busy {
            [ORANGE, GOLD, LILAC][avatar]
        } else {
            MUTED
        };
        for (dy, &bits) in AVATARS[avatar].iter().enumerate() {
            for dx in 0..9 {
                if bits & (1 << dx) != 0 {
                    self.rect(
                        [
                            LEFT + dx as f32 * 3.55,
                            y - 14. + dy as f32 * 3.55,
                            3.55,
                            3.55,
                        ],
                        color,
                    );
                }
            }
        }
        self.text([83., y], mono(15), value, format!("{:02}", w.slot));
        self.fit(
            [156., y - 12.],
            330.,
            label(18),
            if busy { TEXT } else { SUB },
            worker_name(w),
        );
        let details = if let Some(j) = &w.job {
            job_detail(j, target, " / ")
        } else {
            fallback(&w.note, target).to_owned()
        };
        self.fit([156., y + 14.], 330., mono(13), MUTED, details);
        self.dot([504., y], 4., ink);
        if matches!(w.state, WorkerState::Idle) {
            self.dot([504., y], 3., if active { 0x31251e } else { BG });
        }
        self.text([517., y], label(15), ink, state);
        if let Some(cpu) = w.cpu_pct.filter(|n| n.is_finite()) {
            self.meter([676., y - 3., 62., 6.], cpu as f32 / 100., ORANGE);
        }
        self.fit([748., y], 90., mono(15), value, percent(w.cpu_pct));
        let mem = memory(w.memory_bytes);
        let (n, unit) = mem.split_once(' ').unwrap_or((&mem, ""));
        let width = self.fit([852., y], 73., mono(15), value, n);
        self.text([861. + width, y], mono(15), MUTED, unit);
        self.fit(
            [1005., y],
            123.,
            mono(15),
            value,
            if busy {
                clock(w.elapsed_secs.into())
            } else {
                NA.into()
            },
        );
        self.icon(
            Icon::Next,
            [1145., y],
            18.,
            if active { ORANGE } else { MUTED },
        );
    }

    fn session(&mut self, s: &Snapshot, top: f32) {
        let mut recent: Vec<_> = s.runs.iter().filter(|r| r.boot_id == s.boot_id).collect();
        recent.sort_by_key(|r| {
            std::cmp::Reverse((r.started.saturating_add(r.duration_secs.into()), r.id))
        });
        let stats = Summary::from_runs(recent.iter().copied());
        self.band(top, self.height - FOOT, BG);
        self.rect([0., top, W, 1.], LINE);
        let y = (top + self.height - FOOT) * 0.5;
        self.icon(Icon::Clock, [44., y], 16., SUB);
        let more = f32::from(self.text_boost) * 3.;
        self.text([58., y], body(15), SUB, "Uptime");
        self.fit(
            [113. + more, y],
            100.,
            mono(15),
            PAPER,
            clock(s.system.uptime_secs),
        );
        self.rect([213. + more, y - 10., 1., 20.], 0x42423d);
        let w = self.text([243., y], mono(15), PAPER, stats.total.to_string());
        self.text(
            [249. + w, y],
            body(15),
            SUB,
            if stats.total == 1 { "run" } else { "runs" },
        );
        if let Some(rate) = stats.rate {
            self.histogram([325., y - 13., 173., 26.], &recent, None, None, false);
            let w = self.text([527., y], mono(15), MINT, format!("{rate}%"));
            self.text([533. + w, y], body(15), SUB, "passed");
            let w = self.text([641., y], mono(15), SALMON, stats.failed.to_string());
            self.text([647. + w, y], body(15), SUB, "failed");
            self.text([734., y], body(15), SUB, "Median");
            self.text([789. + more, y], mono(15), PAPER, duration(stats.median));
            if stats.unknown > 0 {
                self.text(
                    [900., y],
                    body(15),
                    GOLD,
                    format!("{} unknown", stats.unknown),
                );
            }
        } else {
            self.text(
                [325., y],
                body(15),
                MUTED,
                "Completed jobs will appear here.",
            );
        }
        self.text([1064., y], label(15), ORANGE, "View runs");
        self.icon(Icon::Next, [1146., y], 16., ORANGE);
    }
}
