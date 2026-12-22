use super::{
    chart::{Trace, peak},
    icons::Icon,
    scene::*,
    typeface::*,
    widgets::*,
};
use runfob_ui::{Metric, Run, Ui};

fn metric(m: Metric) -> (Icon, Ink, &'static str) {
    match m {
        Metric::Cpu => (Icon::Cpu, ORANGE, "Average CPU"),
        Metric::Memory => (Icon::Ram, GOLD, "Peak memory"),
        Metric::Received => (Icon::Down, MINT, "Received"),
        Metric::Sent => (Icon::Up, BLUE, "Sent"),
    }
}

fn total(run: &Run, m: Metric) -> String {
    match m {
        Metric::Cpu => percent(run.avg_cpu_pct),
        Metric::Memory => memory(run.peak_memory_bytes),
        Metric::Received => transfer(run.rx_bytes),
        Metric::Sent => transfer(run.tx_bytes),
    }
}

fn instant(m: Metric, v: f64) -> String {
    match m {
        Metric::Cpu => percent(Some(v)),
        Metric::Memory => memory(Some(v as u64)),
        _ if v >= MIB => format!("{:.1} MiB/s", v / MIB),
        _ if v >= 1024. => format!("{:.1} KiB/s", v / 1024.),
        _ => format!("{v:.0} B/s"),
    }
}

fn readout(trace: &Trace, m: Metric) -> (&'static str, String) {
    let Some(max) = peak(trace) else {
        return ("Samples", NA.to_owned());
    };
    if m == Metric::Cpu {
        let values = trace
            .iter()
            .filter_map(|s| s.1)
            .filter(|v| v.is_finite() && *v >= 0.);
        let average = values.clone().sum::<f64>() / values.count() as f64;
        ("Sample average", instant(m, average))
    } else {
        ("Peak", instant(m, max))
    }
}

fn comparison(r: &Run, other: &Run) -> String {
    let delta = r.duration_secs.abs_diff(other.duration_secs);
    let direction = if r.duration_secs < other.duration_secs {
        "faster"
    } else {
        "slower"
    };
    if delta == 0 {
        format!("Same duration as #{}", other.id)
    } else {
        format!("{} {direction} than #{}", duration(delta), other.id)
    }
}

impl Scene {
    pub fn report(&mut self, ui: &Ui) {
        let Some(run) = ui.current_run() else {
            return self.runs(ui);
        };
        let previous = ui.previous();
        let other = previous.filter(|_| ui.compare);
        let extra = self.height - 716.;
        let measures = TOP + 146. + extra * 0.20;
        let deep = measures + if other.is_some() { 103. } else { 85. } + extra * 0.08;
        let foot = self.height - FOOT - 46.;
        self.report_head(ui, run, previous, measures);
        self.measures(ui, run, other, measures, deep);
        self.band(deep, foot, BG);
        self.rect([580., deep + 14., 1., foot - deep - 28.], LINE);
        self.steps(ui, run, deep, foot);
        self.timeline(ui, run, other, deep, foot);
        self.band(foot, self.height - FOOT, BG);
        self.rect([0., foot, W, 1.], LINE);
        let y = foot + 23.;
        let mut hints = vec![("↑↓", "Steps"), ("←→", "Metrics")];
        if previous.is_some() {
            hints.push((key(ui, "C", "X"), "Compare"));
        }
        let mut x = LEFT;
        for (k, name) in hints {
            x += self.keycap([x, y], k) + 8.;
            x += self.text([x, y], body(14), SUB, name) + 16.;
        }
        let info = if other.is_some() {
            "Chart times align by percentage of each interval."
        } else if run.steps.is_empty() {
            "Step timings are unavailable."
        } else {
            "Select a step to zoom in."
        };
        self.right([RIGHT, y], 580., body(14), SUB, info);
    }

    fn report_head(&mut self, ui: &Ui, r: &Run, prev: Option<&Run>, bottom: f32) {
        self.band(TOP, bottom, BG);
        let y = TOP + (bottom - TOP) * 0.225;
        self.icon(Icon::Left, [45., y], 18., ORANGE);
        self.text([62., y], label(15), ORANGE, "Runs");
        self.text([120., y], body(16), SUB, "/");
        let id_width = self.fit([141., y], 240., mono(15), PAPER, format!("#{}", r.id));
        let end = r.started.saturating_add(r.duration_secs.into());
        let when = if r.started == 0 {
            "Time unavailable".into()
        } else {
            format!("{}–{} UTC", clock(r.started % 86400), clock(end % 86400))
        };
        let current = r.boot_id == ui.snapshot.boot_id;
        let period = if current { "This boot" } else { "Saved boot" };
        let stamp = if r.started != 0 && !current {
            format!("{period} · {} · {when}", utc_date(r.started))
        } else {
            format!("{period} · {when}")
        };
        let edge = if let Some(other) = prev {
            let ink = if ui.compare { ORANGE } else { PAPER };
            let text = if ui.compare {
                "Hide comparison".into()
            } else {
                format!("Compare with #{}", other.id)
            };
            let width = (self.width(label(14), &text) + 46.).min(280.);
            let x = RIGHT - width;
            self.frame(
                [x, y - 18., width, 36.],
                5.,
                if ui.compare { ORANGE } else { 0x53534d },
                BG,
            );
            self.icon(Icon::Switch, [x + 19., y], 16., ink);
            self.fit([x + 35., y], width - 45., label(14), ink, text);
            x - 15.
        } else {
            RIGHT
        };
        self.right([edge, y], 465., mono(13), SUB, &stamp);
        if !r.job.repo.is_empty() && r.job.repo != ui.snapshot.target {
            let x = 162. + id_width;
            self.fit(
                [x, y],
                edge - self.width(mono(13), &stamp) - x - 18.,
                mono(13),
                SUB,
                &r.job.repo,
            );
        }
        let y = bottom - 64.;
        let title_w = self.fit(
            [LEFT, y],
            630.,
            title(26),
            TEXT,
            fallback(&r.job.name, "Unidentified job"),
        );
        self.badge([LEFT + title_w + 16., y], r.outcome, BG);
        self.right(
            [RIGHT, y],
            298.,
            display(30),
            TEXT,
            duration(r.duration_secs),
        );
        self.right(
            [RIGHT, y + 32.],
            320.,
            body(14),
            SUB,
            prev.map_or_else(|| "No earlier match".into(), |o| comparison(r, o)),
        );
        let y = y + 32.;
        let w = self.fit(
            [LEFT, y],
            165.,
            mono(13),
            SUB,
            fallback(&r.job.workflow, NA),
        );
        self.icon(Icon::Branch, [LEFT + w + 27., y], 14., SUB);
        let x = LEFT + w + 39.;
        let w = self.fit([x, y], 165., mono(13), SUB, fallback(&r.job.git_ref, NA));
        let x = x + w + 20.;
        let commit: String = r.job.commit.chars().take(7).collect();
        let w = self.text([x, y], mono(13), SUB, fallback(&commit, NA));
        let x = x + w + 20.;
        self.text([x, y], mono(13), SUB, format!("Worker {:02}", r.slot));
        if r.job.run_id != 0 {
            self.fit(
                [x + 99., y],
                735. - x,
                mono(13),
                SUB,
                format!("GitHub #{}", r.job.run_id),
            );
        }
    }

    fn measures(&mut self, ui: &Ui, run: &Run, other: Option<&Run>, top: f32, bottom: f32) {
        self.band(top, bottom, SURFACE);
        self.rect([0., top, W, 1.], LINE);
        self.rect([0., bottom - 1., W, 1.], LINE);
        let w = W / 4.;
        for (i, m) in [Metric::Cpu, Metric::Memory, Metric::Received, Metric::Sent]
            .into_iter()
            .enumerate()
        {
            let x = i as f32 * w;
            let (icon, ink, s) = metric(m);
            if m == ui.metric {
                self.rect([x, top + 1., w, bottom - top - 2.], 0x252523);
                self.rect([x, bottom - 4., w, 3.], ink);
            }
            if i > 0 {
                self.rect([x, top, 1., bottom - top], LINE);
            }
            let y = (top + bottom) / 2. - if other.is_some() { 26. } else { 17. };
            self.icon(icon, [x + 44., y], 16., ink);
            self.text([x + 60., y], label(14), 0xcecec7, s);
            self.fit([x + 36., y + 27.], 245., display(26), TEXT, total(run, m));
            if let Some(other) = other {
                self.fit(
                    [x + 36., y + 53.],
                    245.,
                    body(13),
                    SUB,
                    format!("vs {}", total(other, m)),
                );
            }
        }
    }

    fn steps(&mut self, ui: &Ui, run: &Run, top: f32, bottom: f32) {
        self.text([LEFT, top + 28.], title(26), TEXT, "Step timings");
        let available = bottom - top - 55.;
        let visible = ((available / 32.).floor() as usize).max(1);
        let n = run.steps.len() + 1;
        let row_h = (available / n.min(visible).max(1) as f32).min(37.);
        let selected = ui.step.map_or(0, |i| i.saturating_add(1)).min(n - 1);
        let start = selected.saturating_sub(visible - 1);
        if n > visible {
            self.right(
                [539., top + 28.],
                200.,
                mono(13),
                SUB,
                format!("{}–{} of {}", start + 1, (start + visible).min(n), n),
            );
        }
        for i in start..(start + visible).min(n) {
            let y = top + 44. + (i - start) as f32 * row_h + row_h * 0.5;
            let (icon, mark, name, time) = if i == 0 {
                (Icon::Clock, PAPER, "Whole job", run.duration_secs)
            } else {
                let step = &run.steps[i - 1];
                let (_, ink, img) = result(step.outcome);
                (
                    img,
                    ink,
                    fallback(&step.name, "Unnamed step"),
                    step.duration_secs,
                )
            };
            let active = i == selected;
            let ink = if active { ORANGE } else { PAPER };
            if active {
                self.round([LEFT, y - row_h / 2., 509., row_h], 5., 0x382a22);
                self.round([LEFT, y - row_h / 2., 3., row_h], 2., ORANGE);
            }
            self.icon(icon, [54., y], 16., if active { ORANGE } else { mark });
            self.fit([75., y], 260., label(15), ink, name);
            let d = duration(time);
            if i > 0 {
                self.meter(
                    [348., y - 2.5, if d.len() > 5 { 95. } else { 123. }, 5.],
                    time as f32 / run.duration_secs.max(1) as f32,
                    if active { ORANGE } else { 0xc8c7bf },
                );
            }
            self.right([535., y], 86., mono(14), ink, d);
        }
        if n == 1 {
            self.text(
                [75., top + 111.],
                body(15),
                SUB,
                "No verified step timings.",
            );
        }
    }

    fn timeline(&mut self, ui: &Ui, run: &Run, other: Option<&Run>, top: f32, bottom: f32) {
        let m = ui.metric;
        let ink = metric(m).1;
        let x = 617.;
        let y = top + 28.;
        let w = self.text([x, y], title(26), TEXT, m.label());
        let name = ui
            .step
            .and_then(|i| run.steps.get(i))
            .map_or("Whole job", |step| &step.name);
        self.fit([x + w + 12., y], RIGHT - x - w - 12., body(15), SUB, name);
        let trace = ui.trace(run);
        let previous = other.map(|r| ui.trace(r)).unwrap_or_default();
        let (caption, value) = readout(&trace, m);
        let y = top + 75.;
        let w = self.text([x, y], mono(13), SUB, caption);
        self.fit([x + w + 10., y], 210., display(22), ink, value);
        let max = peak(&trace)
            .unwrap_or_default()
            .max(peak(&previous).unwrap_or_default());
        let scale = match m {
            Metric::Cpu => 100.,
            Metric::Memory => (max / GIB).ceil().max(4.) * GIB,
            _ => (max * 1.12).max(1.),
        };
        let window = ui.window(run).unwrap_or_default();
        let chart = [x, top + 108., RIGHT - x, bottom - top - 150.];
        self.grid(chart, 5);
        let base = bottom - 42.;
        if peak(&trace).is_some() {
            self.trace(chart, &trace, window, scale, ink, Curve::Fill(base));
        } else {
            self.center(
                [(x + RIGHT) / 2., top + 108. + chart[3] * 0.5],
                420.,
                body(15),
                SUB,
                "No samples in this interval",
            );
        }
        if let Some(other) = other {
            if let Some(range) = ui.window(other).filter(|_| peak(&previous).is_some()) {
                let label = format!("#{}", other.id);
                let width = self.width(mono(13), &label).min(153.);
                self.right([RIGHT, y], 153., mono(13), SUB, label);
                self.plot(
                    vec![[RIGHT - width - 30., y], [RIGHT - width - 8., y]],
                    PAPER,
                    Curve::Dashed,
                );
                self.trace(chart, &previous, range, scale, 0xcac9c0, Curve::Dashed);
            } else {
                self.right([RIGHT, y], 204., body(14), SUB, "No matching samples");
            }
        }
        self.right([RIGHT, top + 117.], 170., mono(11), SUB, instant(m, scale));
        let y = bottom - 24.;
        self.text([x, y], mono(12), SUB, duration(window.0));
        self.center(
            [(x + RIGHT) / 2., y],
            146.,
            mono(12),
            SUB,
            duration(window.0.midpoint(window.1)),
        );
        self.right([RIGHT, y], 146., mono(12), SUB, duration(window.1));
    }
}
