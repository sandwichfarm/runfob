use super::{icons::Icon, scene::*, typeface::*, widgets::*};
use runfob_ui::{Outcome, PAGE_SIZE, Period, Run, Summary, Ui};

impl Scene {
    pub fn runs(&mut self, ui: &Ui) {
        let scoped = ui.scoped();
        let stats = Summary::from_runs(scoped.iter().copied());
        let runs = ui.runs();
        let extra = self.height - 706.;
        let summary = TOP + 52. + extra * 0.10;
        let filters = summary + 114. + extra * 0.28;
        let table = filters + 83. + extra * 0.08;
        let page = self.height - FOOT - 47. - extra * 0.13;
        let row_h = (page - table) / PAGE_SIZE as f32;
        let start = ui.selected.min(runs.len().saturating_sub(1)) / PAGE_SIZE * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(runs.len());

        self.band(TOP, summary, BG);
        let y = (TOP + summary) * 0.5;
        self.text([LEFT, y], title(26), TEXT, "Runs");
        self.text(
            [111., y],
            body(15),
            SUB,
            match ui.period {
                Period::Current => "Since startup",
                Period::Saved => "Saved on USB",
                Period::All => "Current and saved jobs",
            },
        );
        self.filter_button([998., y, 156., 34.], ui.period.label(), key(ui, "T", "RB"));
        self.summary(ui, &scoped, stats, summary, filters);
        self.filters(ui, stats, filters, table);
        self.band(table, page, BG);
        for (i, &run) in runs[start..end].iter().enumerate() {
            self.run_row(
                run,
                ui,
                ui.selected == start + i,
                table + i as f32 * row_h,
                row_h,
            );
        }
        if runs.is_empty() {
            let y = (table + page) * 0.5;
            self.icon(Icon::History, [W / 2., y - 43.], 32., MUTED);
            self.center([W / 2., y], 800., title(24), TEXT, "No matching jobs");
            self.center(
                [W / 2., y + 33.],
                840.,
                body(16),
                SUB,
                if stats.total > 0 {
                    "Change the result filter to see other outcomes."
                } else if ui.period == Period::Saved {
                    "Saved summaries appear here when encrypted history is available."
                } else {
                    "Completed jobs appear here after the worker finishes."
                },
            );
        }
        self.band(page, self.height - FOOT, BG);
        self.rect([0., page, W, 1.], LINE);
        let y = (page + self.height - FOOT) * 0.5;
        let count = match runs.len() {
            0 => "0 jobs".into(),
            1 => "1 job".into(),
            total => format!("{}–{end} of {total} jobs", start + 1),
        };
        self.text([LEFT, y], body(14), SUB, count);
        self.hints(
            [780., y],
            &[
                ("↑↓", "Select"),
                ("←→", "Filter"),
                (key(ui, "Enter", "A"), "Inspect"),
            ],
        );
        if !ui.gamepad && runs.len() > PAGE_SIZE {
            self.hints([RIGHT, y], &[("PgUp", "Previous"), ("PgDn", "Next")]);
        }
    }

    fn filter_button(&mut self, [x, y, w, h]: Box2, name: &str, shortcut: &str) {
        self.frame([x, y - h / 2., w, h], 5., 0x484842, 0x242421);
        self.fit(
            [x + 11., y],
            w - 34. - self.width(mono(12), shortcut),
            label(14),
            TEXT,
            name,
        );
        let shortcut_w = (self.width(mono(12), shortcut) + 10.).max(21.);
        self.keycap([x + w - 10. - shortcut_w, y], shortcut);
    }

    fn summary(&mut self, ui: &Ui, scoped: &[&Run], stats: Summary, top: f32, bottom: f32) {
        self.band(top, bottom, SURFACE);
        self.rect([0., top, W, 1.], LINE);
        self.rect([0., bottom - 1., W, 1.], LINE);
        let mid = (top + bottom) / 2.;
        let delta = (bottom - top) * 0.285;
        for x in [192., 349., 506., 688.] {
            self.rect([x, top + 15., 1., bottom - top - 30.], 0x41413c);
        }
        for (x, name, info) in [
            (
                36.,
                "Completed",
                if stats.total == 1 {
                    "job run"
                } else {
                    "job runs"
                }
                .into(),
            ),
            (
                228.,
                "Pass rate",
                format!("{} of {}", stats.passed, stats.total),
            ),
            (385., "Median time", "per job".into()),
            (
                541.,
                "Worker time",
                ui.slot
                    .map_or_else(|| "all slots".into(), |n| format!("worker {n:02}")),
            ),
        ] {
            self.text([x, mid - delta], label(15), PAPER, name);
            self.text([x, mid + delta], body(13), SUB, info);
        }
        self.text([LEFT, mid], display(34), TEXT, stats.total.to_string());
        let pass = stats.rate.map_or_else(|| NA.to_owned(), |v| v.to_string());
        let width = self.text([228., mid], display(34), MINT, pass);
        if stats.rate.is_some() {
            self.text([228. + width, mid + 4.], display(21), MINT, "%");
        }
        let median = if stats.total == 0 {
            NA.into()
        } else {
            duration(stats.median)
        };
        let size = if median.len() > 5 { 25 } else { 34 };
        self.fit([385., mid], 119., display(size), TEXT, median);
        if stats.seconds < 6000 {
            let w = self.text(
                [541., mid],
                display(34),
                TEXT,
                (stats.seconds / 60).to_string(),
            );
            let w2 = self.text([541. + w, mid + 4.], display(21), TEXT, "m");
            let w3 = self.text(
                [549. + w + w2, mid],
                display(34),
                TEXT,
                (stats.seconds % 60).to_string(),
            );
            self.text([549. + w + w2 + w3, mid + 4.], display(21), TEXT, "s");
        } else {
            self.fit([541., mid], 143., display(24), TEXT, clock(stats.seconds));
        }
        let x = 724.;
        let y = mid - delta;
        let width = self.text(
            [x, y],
            label(15),
            PAPER,
            if ui.peak { "Peak memory" } else { "Duration" },
        );
        self.keycap([x + width + 9., y], key(ui, "C", "X"));
        self.right(
            [RIGHT, y],
            224.,
            body(13),
            SUB,
            if scoped.len() > 96 {
                "Last 96 · oldest → newest"
            } else {
                "Oldest → newest"
            },
        );
        let graph = [x, y + 17., RIGHT - x, bottom - y - 32.];
        self.grid(graph, 4);
        self.histogram(graph, scoped, ui.current_run(), ui.outcome, ui.peak);
    }

    fn filters(&mut self, ui: &Ui, stats: Summary, top: f32, bottom: f32) {
        use Outcome::*;
        self.band(top, bottom, BG);
        let y = top + (bottom - top - 23.) / 2.;
        let mut x = LEFT;
        for (kind, n) in [
            (None, stats.total),
            (Some(Passed), stats.passed),
            (Some(Failed), stats.failed),
            (Some(Canceled), stats.canceled),
            (Some(Skipped), stats.skipped),
            (Some(Unknown), stats.unknown),
        ] {
            let active = kind == ui.outcome;
            let name = kind.map_or("All", |o| result(o).0);
            let value = n.to_string();
            let dot = if kind.is_some() { 13. } else { 0. };
            let text_w = self.width(label(14), name);
            let w = dot + 27. + text_w + self.width(mono(12), &value);
            if active {
                self.round([x, y - 17., w, 34.], 5., 0x393935);
            }
            if let Some(o) = kind {
                self.dot([x + 12., y], 3., result(o).1);
            }
            self.text(
                [x + 10. + dot, y],
                label(14),
                if active { TEXT } else { SUB },
                name,
            );
            self.text([x + 17. + dot + text_w, y], mono(12), SUB, value);
            x += w + 4.;
        }
        let slot = ui
            .slot
            .map_or_else(|| "All workers".into(), |n| format!("Worker {n:02}"));
        let order_key = key(ui, "O", "Select");
        let order_w =
            (self.width(label(14), "Highest peak") + self.width(mono(12), order_key) + 41.)
                .max(172.);
        let slot_w =
            (self.width(label(14), "All workers") + self.width(mono(12), "LB") + 41.).max(143.);
        self.filter_button(
            [RIGHT - order_w - slot_w - 10., y, slot_w, 34.],
            &slot,
            key(ui, "W", "LB"),
        );
        self.filter_button(
            [RIGHT - order_w, y, order_w, 34.],
            ui.order.label(),
            order_key,
        );
        for (x, name) in [
            (36., "RUN"),
            (133., "JOB"),
            (419., "RESULT"),
            (561., "SLOT"),
            (637., "DURATION"),
            (767., "AVG CPU"),
            (887., "PEAK RAM"),
            (1029., "END · UTC"),
        ] {
            self.text([x, bottom - 18.], mono(12), MUTED, name);
        }
    }

    fn run_row(&mut self, r: &Run, ui: &Ui, selected: bool, top: f32, h: f32) {
        if selected {
            self.selected(top, h);
        } else {
            self.rect([0., top, W, 1.], 0x343430);
        }
        let y = top + h / 2.;
        let id = format!("#{}", r.id);
        let id = if self.width(mono(14), &id) > 89. {
            format!("#…{}", &id[id.len() - 6..])
        } else {
            id
        };
        self.fit(
            [LEFT, y],
            89.,
            mono(14),
            if selected { ORANGE } else { SUB },
            id,
        );
        self.fit(
            [133., y - 10.],
            274.,
            label(16),
            TEXT,
            fallback(&r.job.name, "Unidentified job"),
        );
        self.fit(
            [133., y + 11.],
            274.,
            mono(12),
            MUTED,
            job_detail(&r.job, &ui.snapshot.target, " · "),
        );
        self.badge([419., y], r.outcome, if selected { 0x30251e } else { BG });
        self.text([561., y], mono(14), SUB, format!("{:02}", r.slot));
        self.fit([637., y], 120., mono(14), PAPER, duration(r.duration_secs));
        self.text([767., y], mono(14), PAPER, percent(r.avg_cpu_pct));
        self.fit(
            [887., y],
            135.,
            mono(14),
            PAPER,
            memory(r.peak_memory_bytes),
        );
        let end = r.started.saturating_add(r.duration_secs.into());
        let show_date = ui.period != Period::Current && r.started != 0;
        self.text(
            [1029., if show_date { y - 10. } else { y }],
            mono(14),
            SUB,
            if r.started == 0 {
                NA.into()
            } else {
                clock(end % 86400)[..5].to_owned()
            },
        );
        if show_date {
            self.text([1029., y + 11.], mono(12), MUTED, utc_date(end));
        }
        self.icon(Icon::Next, [1146., y], 16., SUB);
    }
}
