//! Side panels remain keyboard navigable at the minimum display height.

use super::{icons::Icon, scene::*, typeface::*, widgets::*, workers::worker_name};
use runfob_ui::{MAX_WORKERS, Panel, Setting, Summary, Ui, WorkerState};

const X: f32 = 781.;
const END: f32 = 1162.;
const WIDTH: f32 = END - X;
const DRAWER: Ink = 0x232320;
const RULE: Ink = 0x42423d;

impl Scene {
    fn drawer_frame(&mut self, ui: &Ui, heading: &str) -> f32 {
        self.overlay = true;
        self.band(0., self.height, 0x9c0e0e0d);
        self.rect([752., 0., 438., self.height], DRAWER);
        self.rect([752., 0., 1., self.height], 0x4b4b45);
        self.fit([X, 43.], 305., title(26), TEXT, heading);
        self.keycap(
            [1096., 43.],
            if ui.panel == Panel::Save {
                "Esc"
            } else {
                key(ui, "Esc", "B")
            },
        );
        self.icon(Icon::Close, [1147., 43.], 18., TEXT);

        let msg = notice(ui);
        let mut bottom = self.height - 16.;
        if !msg.is_empty() {
            bottom -= 60.;
            self.callout(bottom, msg);
        }
        bottom
    }

    pub fn drawer(&mut self, ui: &Ui) {
        let enter = key(ui, "Enter", "A");
        match ui.panel {
            Panel::Settings => {
                let bottom = self.drawer_frame(ui, "Settings");
                self.settings(ui, bottom - 41.);
                self.hints(
                    [END, bottom - 13.],
                    &[("↑↓", "Select"), ("←→", "Adjust"), (enter, "Open")],
                );
            }
            Panel::Worker => {
                let heading = ui
                    .current_worker()
                    .map_or_else(|| "Worker".into(), |w| format!("Worker {:02}", w.slot));
                let bottom = self.drawer_frame(ui, &heading);
                self.worker_details(ui, bottom - 41.);
                self.hints(
                    [END, bottom - 13.],
                    &[("↑↓", "Change worker"), (enter, "View runs")],
                );
            }
            Panel::Host => {
                let bottom = self.drawer_frame(ui, "System details");
                self.host(ui, bottom - 42.);
                self.hints([END, bottom - 13.], &[(enter, "Settings")]);
            }
            Panel::Save => {
                self.drawer_frame(ui, "Save defaults");
                self.save(ui);
            }
            Panel::Shutdown => {
                self.drawer_frame(ui, "Drain and power off");
                self.shutdown(ui, enter);
            }
            Panel::None => {}
        }
    }

    fn callout(&mut self, top: f32, text: &str) {
        self.rect([X, top, WIDTH, 49.], 0x393228);
        self.rect([X, top, 2., 49.], GOLD);
        let face = body(14);
        let at = face.enlarged(self.text_boost).first_line(text, WIDTH - 30.);
        if at == text.len() {
            self.text([X + 15., top + 24.], face, 0xf6cb8b, text);
        } else {
            self.fit(
                [X + 15., top + 15.],
                WIDTH - 30.,
                face,
                0xf6cb8b,
                &text[..at],
            );
            self.fit(
                [X + 15., top + 34.],
                WIDTH - 30.,
                face,
                0xf6cb8b,
                text[at..].trim_start(),
            );
        }
    }

    fn settings(&mut self, ui: &Ui, bottom: f32) {
        let s = &ui.snapshot;
        let prefs = &s.settings;
        let items = ui.settings();
        let top = 75.;
        let item_h = ((bottom - top - 68.) / items.len() as f32).min(60.);
        let explanation = match items.get(ui.setting) {
            Some(Setting::History) => {
                "Save encrypted job summaries on this USB. Logs stay out of history."
            }
            Some(Setting::Save) => "Unlock the USB to keep these settings for future boots.",
            Some(Setting::Motion) => {
                "Show recent peaks in place of scrolling CPU and network graphs."
            }
            Some(Setting::Shutdown) => "Wait for active jobs to finish before shutting down.",
            Some(Setting::Retry) => "Retry the connection and worker registration.",
            _ if s.detached => "Session only. The encrypted USB is detached.",
            _ => "Changes apply now. Active jobs will finish.",
        };
        self.callout(top + item_h + 10., explanation);
        for (index, setting) in items.into_iter().enumerate() {
            use Setting::*;
            let y = top + index as f32 * item_h + if index > 0 { 68. } else { 0. };
            let mid = y + item_h / 2.;
            let active = index == ui.setting;
            self.rect([X, y, WIDTH, 1.], RULE);
            if active {
                self.round([X - 7., y + 1., WIDTH + 14., item_h - 2.], 4., 0x392b23);
                self.rect([X - 7., y + 1., 3., item_h - 2.], ORANGE);
            }
            let name = if setting == Pause && s.paused {
                "Resume intake"
            } else {
                setting.label()
            };
            let max = s.auto_capacity.max(s.capacity).min(MAX_WORKERS);
            let detail = match setting {
                Workers => format!(
                    "{} of {max} {} enabled",
                    s.capacity,
                    if max == 1 { "slot" } else { "slots" }
                ),
                History => "Encrypted summaries only. No job logs.".into(),
                Save => "Session only until you save.".into(),
                _ => String::new(),
            };
            let y = if detail.is_empty() { mid } else { mid - 9. };
            self.text(
                [X + 4., y],
                label(16),
                if active { FOCUS } else { TEXT },
                name,
            );
            if !detail.is_empty() {
                self.fit(
                    [X + 4., mid + 10.],
                    if setting == Workers { 242. } else { 300. },
                    body(13),
                    SUB,
                    detail,
                );
            }
            match setting {
                Workers => {
                    let n = prefs.workers;
                    let cap = if n == 0 {
                        "Auto".to_owned()
                    } else {
                        n.to_string()
                    };
                    self.frame(
                        [END - 102., mid - 15., 97., 30.],
                        5.,
                        if active { ORANGE } else { MUTED },
                        DRAWER,
                    );
                    self.center([END - 53., mid], 52., label(15), TEXT, cap);
                    self.icon(
                        Icon::Left,
                        [END - 88., mid],
                        14.,
                        if n > 0 { TEXT } else { MUTED },
                    );
                    self.icon(
                        Icon::Next,
                        [END - 18., mid],
                        14.,
                        if n < max { TEXT } else { MUTED },
                    );
                }
                Sound => self.toggle(mid, prefs.sound),
                Compact => self.toggle(mid, prefs.compact),
                Motion => self.toggle(mid, prefs.reduce_motion),
                History => self.toggle(mid, prefs.keep_history),
                Host | Save | Pause | Retry | Shutdown => {
                    let icon = match setting {
                        Host => Icon::Host,
                        Shutdown => Icon::Power,
                        Retry => Icon::History,
                        Pause if s.paused => Icon::Play,
                        Pause => Icon::Pause,
                        _ => Icon::Next,
                    };
                    self.icon(
                        icon,
                        [END - 16., mid],
                        18.,
                        if active { ORANGE } else { SUB },
                    );
                }
            }
        }
    }

    fn toggle(&mut self, y: f32, on: bool) {
        self.round(
            [END - 46., y - 12., 42., 24.],
            12.,
            if on { ORANGE } else { 0x65665f },
        );
        self.dot(
            [if on { END - 16. } else { END - 34. }, y],
            8.,
            if on { DRAWER } else { 0xffffff },
        );
    }

    fn rows(&mut self, top: f32, bottom: f32, values: &[(&str, String)]) {
        let h = ((bottom - top) / values.len() as f32).min(37.);
        for (i, (k, value)) in values.iter().enumerate() {
            let y = top + h * (i as f32 + 0.5);
            let w = self.text([X, y], body(16), SUB, k);
            self.right(
                [END, y],
                WIDTH - w - 12.,
                mono(14),
                TEXT,
                fallback(value, NA),
            );
        }
    }

    fn worker_details(&mut self, ui: &Ui, bottom: f32) {
        let Some(w) = ui.current_worker() else {
            self.callout(82., "Worker is no longer available.");
            return;
        };
        let s = &ui.snapshot;
        let (state, color) = status(w.state);
        self.text([X, 86.], mono(13), color, state.to_uppercase());
        self.fit([X, 119.], WIDTH, title(25), TEXT, worker_name(w));
        let target = w.job.as_ref().map_or(&s.target, |j| &j.repo);
        self.fit([X, 151.], WIDTH, body(16), SUB, fallback(target, &s.target));
        let mut details = Vec::new();
        if let Some(job) = &w.job {
            details.extend([
                ("Workflow", job.workflow.clone()),
                ("Branch", job.git_ref.clone()),
                ("Commit", job.commit.chars().take(12).collect()),
            ]);
        }
        let busy = matches!(w.state, WorkerState::Running | WorkerState::Draining);
        if busy {
            details.push(("Elapsed", clock(w.elapsed_secs.into())));
        }
        details.extend([
            ("CPU · quota", percent(w.cpu_pct)),
            ("Memory", memory(w.memory_bytes)),
            ("Workspace", memory(w.scratch_bytes)),
            (
                "Traffic",
                format!("{} ↓  {} ↑", transfer(w.rx_bytes), transfer(w.tx_bytes)),
            ),
            ("Toolkits", s.tools.join(" · ")),
        ]);
        if !w.runner_name.is_empty() {
            details.push(("Runner", w.runner_name.clone()));
        }
        self.rows(178., bottom - 139., &details);
        let info = if busy {
            "This workspace will be cleared when the job ends."
        } else if w.state == WorkerState::Idle {
            "Registered and listening for one job."
        } else {
            "No new jobs will start here."
        };
        self.callout(bottom - 122., fallback(&w.note, info));
        let stats = Summary::from_runs(
            s.runs
                .iter()
                .filter(|r| r.slot == w.slot && r.boot_id == s.boot_id),
        );
        self.rect([X, bottom - 56., WIDTH, 1.], RULE);
        self.text(
            [X, bottom - 37.],
            label(16),
            ORANGE,
            format!("Runs on worker {:02}", w.slot),
        );
        let summary = if let Some(rate) = stats.rate {
            format!(
                "{} completed · {rate}% passed · {} median",
                stats.total,
                duration(stats.median)
            )
        } else {
            "No completed jobs this boot".into()
        };
        self.text([X, bottom - 15.], body(14), SUB, summary);
        self.icon(Icon::Next, [END - 9., bottom - 26.], 18., ORANGE);
    }

    fn host(&mut self, ui: &Ui, bottom: f32) {
        let s = &ui.snapshot;
        let sys = &s.system;
        let (mode, _, ink) = boot(s.mode, s.detached);
        self.text([X, 85.], mono(13), ink, mode);
        self.fit(
            [X, 119.],
            WIDTH,
            label(18),
            TEXT,
            fallback(&sys.model, "System information unavailable"),
        );
        let cpus = if sys.effective_cpus > 0. {
            format!("{:.1}", sys.effective_cpus)
        } else {
            NA.into()
        };
        let free = |n, total| {
            if total > 0 {
                format!("{} / {} GiB", gib(n), gib(total))
            } else {
                NA.into()
            }
        };
        self.rows(
            142.,
            bottom - 72.,
            &[
                ("CPU cores", cpus),
                (
                    "Memory available",
                    free(sys.available_bytes, sys.memory_bytes),
                ),
                (
                    "Workspace free",
                    free(sys.scratch_free_bytes, sys.scratch_bytes),
                ),
                (
                    "Worker limit",
                    format!(
                        "{} of {} detected",
                        s.capacity,
                        s.capacity.max(s.auto_capacity)
                    ),
                ),
                ("Uptime", clock(sys.uptime_secs)),
                ("Interface", sys.interface.clone()),
                ("Address", sys.address.clone()),
                ("Gateway", sys.gateway.clone()),
                ("Toolkits", s.tools.join(" · ")),
                ("Labels", s.labels.join(" · ")),
            ],
        );
        self.callout(
            bottom - 55.,
            fallback(
                &s.limit_reason,
                "Capacity follows available CPU, memory and workspace storage.",
            ),
        );
    }

    fn save(&mut self, ui: &Ui) {
        self.text(
            [X, 100.],
            body(16),
            PAPER,
            "Enter your boot passphrase to update the",
        );
        self.text([X, 124.], body(16), PAPER, "encrypted profile on this USB.");
        self.text([X, 189.], label(15), TEXT, "Boot passphrase");
        self.frame([X, 210., WIDTH, 54.], 6., ORANGE, BG);
        // The renderer receives only a count. No credential enters the scene.
        let len = ui.mask_len.min(20);
        for i in 0..len {
            self.dot([X + 20. + i as f32 * 14., 237.], 3.7, TEXT);
        }
        self.rect([X + 16. + len as f32 * 14., 226., 2., 22.], ORANGE);
        self.hints(
            [END, 300.],
            &[("Esc", "Cancel"), ("Enter", "Unlock and save")],
        );
    }

    fn shutdown(&mut self, ui: &Ui, enter: &str) {
        let count = ui
            .snapshot
            .workers
            .iter()
            .filter(|w| matches!(w.state, WorkerState::Running | WorkerState::Draining))
            .count();
        if count == 0 {
            self.text([X, 106.], body(16), PAPER, "No jobs are running.");
            self.text(
                [X, 131.],
                body(16),
                PAPER,
                "runfob will clear temporary workspaces",
            );
        } else {
            let noun = if count == 1 { "job" } else { "jobs" };
            self.text(
                [X, 106.],
                body(16),
                PAPER,
                format!("Stop taking jobs and wait for {count} active {noun}"),
            );
            self.text(
                [X, 131.],
                body(16),
                PAPER,
                "to finish. Then clear temporary workspaces",
            );
        }
        self.text([X, 156.], body(16), PAPER, "and power off this machine.");
        for (y, active, name) in [
            (232., ui.shutdown_confirm, "Drain and power off"),
            (290., !ui.shutdown_confirm, "Cancel"),
        ] {
            self.frame(
                [X, y - 22., WIDTH, 44.],
                6.,
                if active { ORANGE } else { MUTED },
                if active { ORANGE } else { DRAWER },
            );
            self.center(
                [X + WIDTH / 2., y],
                WIDTH,
                label(16),
                if active { BG } else { TEXT },
                name,
            );
        }
        self.hints([END, 347.], &[("↑↓", "Select"), (enter, "Confirm")]);
    }
}
