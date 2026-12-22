//! Shared controls and consistent units for all three views.

use super::{icons::Icon, scene::*, typeface::*};
use runfob_ui::{BootMode, Job, Outcome, Panel, Run, Screen, Ui, WorkerState};
use time::OffsetDateTime;

pub(crate) const TOP: f32 = 78.;
pub(crate) const FOOT: f32 = 57.;
pub(crate) const MIB: f64 = 1_048_576.;
pub(crate) const GIB: f64 = 1024. * MIB;
pub(crate) const NA: &str = "—";

pub(crate) fn fallback<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    if s.trim().is_empty() { fallback } else { s }
}

pub(crate) fn notice(ui: &Ui) -> &str {
    fallback(&ui.notice, &ui.snapshot.message)
}

pub(crate) fn job_detail(job: &Job, target: &str, divider: &str) -> String {
    let workflow = fallback(&job.workflow, NA);
    let branch = fallback(&job.git_ref, NA);
    if job.repo.is_empty() || job.repo == target {
        format!("{workflow}{divider}{branch}")
    } else {
        format!("{} · {workflow}{divider}{branch}", job.repo)
    }
}

pub(crate) fn utc_date(timestamp: u64) -> String {
    i64::try_from(timestamp)
        .ok()
        .and_then(|secs| OffsetDateTime::from_unix_timestamp(secs).ok())
        .map_or_else(|| NA.to_owned(), |instant| instant.date().to_string())
}

pub(crate) fn clock(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub(crate) fn duration(seconds: u32) -> String {
    if seconds >= 3600 {
        clock(seconds.into())
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(crate) fn percent(value: Option<f64>) -> String {
    value
        .filter(|v| v.is_finite() && *v >= 0.)
        .map_or_else(|| NA.to_owned(), |v| format!("{v:.0}%"))
}

pub(crate) fn gib(bytes: u64) -> String {
    let n = bytes as f64 / GIB;
    if n.fract() < 0.05 || n >= 100. {
        format!("{n:.0}")
    } else {
        format!("{n:.1}")
    }
}

pub(crate) fn memory(value: Option<u64>) -> String {
    value.map_or_else(
        || NA.into(),
        |v| {
            if (1..107374182).contains(&v) {
                format!("{:.0} MiB", v as f64 / MIB)
            } else {
                format!("{:.1} GiB", v as f64 / GIB)
            }
        },
    )
}

pub(crate) fn transfer(value: Option<u64>) -> String {
    value.map_or_else(
        || NA.into(),
        |v| {
            if v >= GIB as u64 {
                memory(Some(v))
            } else if (1..1048576).contains(&v) {
                format!("{:.0} KiB", v as f64 / 1024.)
            } else {
                format!("{:.0} MiB", v as f64 / MIB)
            }
        },
    )
}

pub(crate) fn status(state: WorkerState) -> (&'static str, Ink) {
    use WorkerState::*;
    match state {
        Offline => ("Offline", MUTED),
        Preparing => ("Preparing", BLUE),
        Registering => ("Registering", BLUE),
        Idle => ("Idle", SUB),
        Running => ("Running", MINT),
        Draining => ("Draining", GOLD),
        Paused => ("Paused", SUB),
        Blocked => ("Blocked", SALMON),
        Cleaning => ("Cleaning", LILAC),
    }
}

pub(crate) fn result(outcome: Outcome) -> (&'static str, Ink, Icon) {
    use Outcome::*;
    match outcome {
        Passed => ("Passed", MINT, Icon::Check),
        Failed => ("Failed", SALMON, Icon::Close),
        Canceled => ("Canceled", GOLD, Icon::Pause),
        Skipped => ("Skipped", BLUE, Icon::Next),
        Unknown => ("Unknown", SUB, Icon::Clock),
    }
}

pub(crate) fn key(ui: &Ui, keyboard: &'static str, controller: &'static str) -> &'static str {
    if ui.gamepad { controller } else { keyboard }
}

pub(crate) fn boot(mode: BootMode, detached: bool) -> (&'static str, Icon, Ink) {
    match mode {
        BootMode::Usb => ("USB · Keep attached", Icon::Plug, GOLD),
        BootMode::Safe => ("Safe graphics · Keep USB attached", Icon::Plug, GOLD),
        BootMode::Ram if detached => ("RAM · USB safe to remove", Icon::Ram, MINT),
        BootMode::Ram => ("RAM · Keep USB attached", Icon::Ram, GOLD),
    }
}

impl Scene {
    pub fn keycap(&mut self, [x, y]: Pos, value: &str) -> f32 {
        let w = (self.width(mono(12), value) + 10.).max(21.);
        self.frame([x, y - 10., w, 20.], 4., 0x565650, SURFACE);
        self.center([x + w * 0.5, y], w, mono(12), 0xc3c4bb, value);
        w
    }

    /// Place input hints from the right, with a consistent gap between actions.
    pub fn hints(&mut self, [mut x, y]: Pos, hints: &[(&str, &str)]) -> f32 {
        for &(button, hint) in hints.iter().rev() {
            x -= self.width(body(14), hint);
            self.text([x, y], body(14), SUB, hint);
            x -= 7. + (self.width(mono(12), button) + 10.).max(21.);
            self.keycap([x, y], button);
            x -= 18.;
        }
        x
    }

    pub fn badge(&mut self, [x, y]: Pos, outcome: Outcome, bg: Ink) {
        let (s, ink, icon) = result(outcome);
        self.dot([x + 7., y], 7.5, ink);
        self.dot([x + 7., y], 6.5, bg);
        self.icon(icon, [x + 7., y], 13., ink);
        self.text([x + 22., y], label(14), ink, s);
    }

    pub fn top(&mut self, ui: &Ui) {
        self.band(0., TOP, 0x1e1e1c);
        self.rect([0., TOP - 1., W, 1.], LINE);
        let y = TOP * 0.5;
        self.icon(Icon::Mark, [55.5, y], 39., 0xef4c24);
        self.text([83., y], title(29), TEXT, "runfob");
        self.rect([190., y - 12., 1., 24.], 0x43433e);
        self.icon(Icon::Branch, [221., y], 17., MUTED);
        self.fit(
            [239., y],
            235.,
            mono(15),
            0xcecec5,
            fallback(&ui.snapshot.target, "No target"),
        );

        let workers = ui.screen == Screen::Workers;
        for (x, w, img, s, active) in [
            (490., 107., Icon::Slots, "Workers", workers),
            (604., 115., Icon::History, "Runs", !workers),
        ] {
            if active {
                self.rect([x, TOP - 4., w, 3.], 0xf66539);
            }
            self.icon(img, [x + 21., y], 18., if active { ORANGE } else { SUB });
            self.text([x + 38., y], label(15), if active { TEXT } else { SUB }, s);
        }
        self.keycap(
            [686. + 2. * f32::from(self.text_boost), y],
            key(ui, "R", "Y"),
        );
        let (state, ink) = if ui.snapshot.stopping {
            ("Stopping", GOLD)
        } else if !ui.snapshot.online {
            ("Offline", SALMON)
        } else if ui.snapshot.paused {
            ("Paused", GOLD)
        } else {
            ("Online", MINT)
        };
        let more = 5. * f32::from(self.text_boost);
        let settings_w = if ui.gamepad { 166. } else { 139. } + more;
        let x = RIGHT - settings_w;
        let sound = ui.snapshot.settings.sound;
        let status_x = x - 80. - self.width(label(16), state);
        self.dot([status_x - 13., y], 8., ink | 0x16000000);
        self.dot([status_x - 13., y], 4., ink);
        self.text([status_x, y], label(16), ink, state);
        self.icon(
            if sound { Icon::Audio } else { Icon::Muted },
            [x - 34., y],
            22.,
            if sound { GOLD } else { PAPER },
        );
        self.frame([x, y - 20., settings_w, 40.], 6., 0x4b4b46, 0x2b2b28);
        self.icon(Icon::Tune, [x + 22., y], 18., PAPER);
        self.text([x + 40., y], label(15), TEXT, "Settings");
        self.keycap([x + 105. + more, y], key(ui, "S", "Start"));
    }

    pub fn bottom(&mut self, ui: &Ui) {
        let top = self.height - FOOT;
        let msg = if ui.panel == Panel::None {
            notice(ui)
        } else {
            ""
        };
        let y = top + if msg.is_empty() { FOOT * 0.5 } else { 16. };
        self.band(top, self.height, SURFACE);
        self.rect([0., top, W, 1.], LINE);
        let (name, icon, color) = boot(ui.snapshot.mode, ui.snapshot.detached);
        self.icon(icon, [45., y], 18., color);
        let w = self.text([63., y], body(14), PAPER, name);
        if !msg.is_empty() {
            self.rect([LEFT, top + 32., 2., 17.], GOLD);
            self.fit(
                [LEFT + 12., top + 41.],
                RIGHT - LEFT - 12.,
                label(14),
                GOLD,
                msg,
            );
        }
        let x = 95. + w;
        self.icon(Icon::Eth, [x, y], 18., SUB);
        self.fit(
            [x + 19., y],
            235.,
            mono(13),
            SUB,
            fallback(&ui.snapshot.system.address, "No address"),
        );
        let edge = if ui.gamepad {
            RIGHT
        } else {
            self.icon(Icon::Power, [RIGHT - 8., y], 19., SUB);
            RIGHT - 24.
        };
        if ui.screen == Screen::Workers {
            let mut hints = vec![
                (key(ui, "↑↓", "D-pad"), "Select"),
                (key(ui, "Enter", "A"), "Inspect"),
            ];
            if !ui.gamepad {
                hints.extend([("H", "Host"), ("M", "Sound"), ("Q", "Power")]);
            }
            self.hints([edge, y], &hints);
        } else {
            self.hints(
                [edge, y],
                &[
                    (key(ui, "Esc", "B"), "Back"),
                    (key(ui, "R", "Y"), "Workers"),
                ],
            );
        }
    }

    pub fn meter(&mut self, [x, y, w, h]: Box2, used: f32, ink: Ink) {
        self.round([x, y, w, h], 2., 0x494941);
        if used > 0. {
            self.round([x, y, w * used.min(1.), h], 2., ink);
        }
    }

    pub fn grid(&mut self, [x, y, w, h]: Box2, divisions: usize) {
        for i in 0..=divisions {
            self.rect([x, y + h * i as f32 / divisions as f32, w, 1.], 0x0effffff);
        }
    }

    pub fn histogram(
        &mut self,
        [x, y, w, h]: Box2,
        runs: &[&Run],
        selected: Option<&Run>,
        filter: Option<Outcome>,
        peak: bool,
    ) {
        // Preserve the last jobs individually. Never aggregate different outcomes.
        let limit = if w > 200. { 96 } else { 24 };
        let runs = &runs[..runs.len().min(limit)];
        let value = |r: &Run| {
            if peak {
                r.peak_memory_bytes
            } else {
                Some(u64::from(r.duration_secs))
            }
        };
        let max = runs
            .iter()
            .filter_map(|r| value(r))
            .max()
            .unwrap_or(1)
            .max(1);
        let step = (w + 3.) / runs.len().max(1) as f32;
        let bar = (step - 3.).clamp(2., 16.);
        for (i, r) in runs.iter().rev().enumerate() {
            let xx = x + step * i as f32;
            let Some(v) = value(r) else {
                self.rect([xx, y + h - 1., bar, 1.], MUTED);
                continue;
            };
            let hh = (v as f32 / max as f32 * h).max(2.);
            let mut color = result(r.outcome).1;
            if selected.is_some_and(|s| s.id == r.id && s.boot_id == r.boot_id) {
                color = ORANGE;
            } else if filter.is_some_and(|o| o != r.outcome) {
                color |= 0x42000000;
            }
            self.round([xx, y + h - hh, bar, hh], 1., color);
        }
    }
}
