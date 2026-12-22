use crate::{
    Control, MAX_WORKERS, Metric, Outcome, Panel, Period, Screen, Setting, Settings, Snapshot, Ui,
};
use std::collections::BTreeSet;

pub const PAGE_SIZE: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Enter,
    Back,
    Settings,
    Sound,
    Pause,
    Runs,
    Host,
    Shutdown,
    Retry,
    Worker,
    Period,
    Order,
    Chart,
}

fn next(index: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    if forward {
        (index + 1) % count
    } else {
        (index + count - 1) % count
    }
}

fn cycle<T: Copy + PartialEq>(current: &mut T, choices: &[T], forward: bool) {
    let i = choices
        .iter()
        .position(|choice| choice == current)
        .unwrap_or_default();
    *current = choices[next(i, choices.len(), forward)];
}

impl Ui {
    /// Hold focus on stable identities as jobs finish, arrive or roll out of
    /// bounded history. Never silently replace a report with a different job.
    pub fn refresh(&mut self, snapshot: Snapshot) {
        if self.snapshot.boot_id != snapshot.boot_id {
            *self = Self::new(snapshot);
            return;
        }
        let worker = self.current_worker().map(|w| w.slot);
        let run = self.current_run().map(|r| (r.boot_id.clone(), r.id));
        let setting = self.settings().get(self.setting).copied();
        self.snapshot = snapshot;
        let worker_index = self
            .snapshot
            .workers
            .iter()
            .position(|w| Some(w.slot) == worker);
        if worker_index.is_none() && self.panel == Panel::Worker {
            self.panel = Panel::None;
            self.notice = "Worker is no longer available.".into();
        }
        self.worker = worker_index.unwrap_or_default();
        let runs = self.runs();
        let run_index =
            run.and_then(|(boot, id)| runs.iter().position(|r| r.id == id && r.boot_id == boot));
        if run_index.is_none() && self.screen == Screen::Report {
            self.screen = Screen::Runs;
            self.notice = "This run left the history window.".into();
        }
        self.selected = run_index.unwrap_or_default();
        if self.screen == Screen::Report {
            if self
                .step
                .is_some_and(|i| self.current_run().is_none_or(|r| i >= r.steps.len()))
            {
                self.step = None;
            }
            if self.compare && self.previous().is_none() {
                self.compare = false;
            }
        }
        self.setting = self
            .settings()
            .iter()
            .position(|s| Some(*s) == setting)
            .unwrap_or_default();
        if self.panel == Panel::Save && self.snapshot.detached {
            self.panel = Panel::Settings;
            self.mask_len = 0;
            self.notice = "USB detached. Settings are session only.".into();
        }
    }

    /// The supervisor is authoritative. A change only becomes effective
    /// after a new snapshot confirms the result.
    pub fn handle(&mut self, action: Action) -> Option<Control> {
        use Action::*;
        self.notice.clear();
        if self.panel == Panel::Save {
            match action {
                Back => {
                    self.panel = Panel::Settings;
                    self.mask_len = 0;
                }
                Enter if self.mask_len > 0 => {
                    self.panel = Panel::Settings;
                    self.mask_len = 0;
                    return Some(Control::Save);
                }
                Enter => self.notice = "Enter your boot passphrase.".into(),
                _ => {}
            }
            return None;
        }
        if self.panel == Panel::Shutdown {
            match action {
                Left | Right | Up | Down => self.shutdown_confirm = !self.shutdown_confirm,
                Back | Enter => {
                    self.panel = Panel::None;
                    if action == Enter && self.shutdown_confirm {
                        self.shutdown_confirm = false;
                        return Some(Control::Shutdown { force: false });
                    }
                    self.shutdown_confirm = false;
                }
                _ => {}
            }
            return None;
        }
        match action {
            Back => {
                if self.panel != Panel::None {
                    self.panel = Panel::None;
                } else {
                    if self.screen == Screen::Report {
                        self.screen = Screen::Runs;
                    } else {
                        self.show_workers();
                    }
                }
            }
            Settings => {
                self.panel = if self.panel == Panel::Settings {
                    Panel::None
                } else {
                    Panel::Settings
                };
            }
            Host => self.panel = Panel::Host,
            Sound => return self.change(Setting::Sound, action),
            Pause => {
                return Some(Control::Pause {
                    paused: !self.snapshot.paused,
                });
            }
            Retry => return Some(Control::Retry),
            Shutdown => {
                self.shutdown_confirm = false;
                self.panel = Panel::Shutdown;
            }
            Runs => {
                let show_runs = self.screen == Screen::Workers;
                self.panel = Panel::None;
                if show_runs {
                    self.open_runs(None);
                } else {
                    self.show_workers();
                }
            }
            _ => match self.panel {
                Panel::Settings => return self.edit(action),
                Panel::Worker => match action {
                    Left | Up | Down | Right => self.select_worker(action),
                    Enter => self.open_runs(self.current_worker().map(|w| w.slot)),
                    _ => {}
                },
                Panel::Host if action == Enter => self.panel = Panel::Settings,
                Panel::None => match self.screen {
                    Screen::Workers => match action {
                        Up | Down | Left | Right => self.select_worker(action),
                        Enter if self.current_worker().is_some() => self.panel = Panel::Worker,
                        _ => {}
                    },
                    Screen::Runs => self.browse(action),
                    Screen::Report => self.report(action),
                },
                _ => {}
            },
        }
        None
    }

    fn select_worker(&mut self, action: Action) {
        self.worker = next(
            self.worker,
            self.snapshot.workers.len(),
            matches!(action, Action::Down | Action::Right),
        );
    }

    fn show_workers(&mut self) {
        self.screen = Screen::Workers;
        self.slot = None;
        self.period = Period::Current;
        self.outcome = None;
        self.step = None;
        self.compare = false;
    }

    fn open_runs(&mut self, slot: Option<u8>) {
        self.screen = Screen::Runs;
        self.panel = Panel::None;
        self.selected = 0;
        self.period = Period::Current;
        self.slot = slot;
        self.outcome = None;
    }

    fn browse(&mut self, action: Action) {
        use Action::*;
        let count = self.runs().len();
        match action {
            Down | Up => self.selected = next(self.selected, count, action == Down),
            PageUp => self.selected = (self.selected / PAGE_SIZE).saturating_sub(1) * PAGE_SIZE,
            PageDown => {
                let target = (self.selected / PAGE_SIZE + 1) * PAGE_SIZE;
                if target < count {
                    self.selected = target;
                }
            }
            Enter if count > 0 => {
                self.screen = Screen::Report;
                self.step = None;
                self.metric = Metric::Cpu;
                self.compare = false;
            }
            Chart => self.peak = !self.peak,
            Left | Right => {
                use Outcome::*;
                cycle(
                    &mut self.outcome,
                    &[
                        None,
                        Some(Passed),
                        Some(Failed),
                        Some(Canceled),
                        Some(Skipped),
                        Some(Unknown),
                    ],
                    action == Right,
                );
                self.selected = 0;
            }
            Worker => {
                let slots: BTreeSet<_> = self
                    .snapshot
                    .workers
                    .iter()
                    .map(|w| w.slot)
                    .chain(self.snapshot.runs.iter().map(|r| r.slot))
                    .collect();
                self.slot = slots
                    .into_iter()
                    .find(|s| self.slot.is_none_or(|cur| *s > cur));
                self.selected = 0;
            }
            Period => {
                self.period = match self.period {
                    crate::Period::Current => crate::Period::Saved,
                    crate::Period::Saved => crate::Period::All,
                    crate::Period::All => crate::Period::Current,
                };
                self.selected = 0;
            }
            Order => {
                self.order = match self.order {
                    crate::Order::Newest => crate::Order::Duration,
                    crate::Order::Duration => crate::Order::Memory,
                    crate::Order::Memory => crate::Order::Newest,
                };
                self.selected = 0;
            }
            _ => {}
        }
    }

    fn report(&mut self, action: Action) {
        use Action::*;
        match action {
            Up | Down => {
                let count = self.current_run().map_or(0, |r| r.steps.len());
                let i = self.step.map_or(0, |n| n + 1);
                self.step = next(i, count + 1, action == Down).checked_sub(1);
            }
            Left | Right => {
                use Metric::*;
                cycle(
                    &mut self.metric,
                    &[Cpu, Memory, Received, Sent],
                    action == Right,
                );
            }
            Chart if self.previous().is_some() => self.compare = !self.compare,
            Chart => self.notice = "No previous run of this job on this ref.".into(),
            _ => {}
        }
    }

    fn edit(&mut self, action: Action) -> Option<Control> {
        use Action::*;
        let items = self.settings();
        match action {
            Up | Down => self.setting = next(self.setting, items.len(), action == Down),
            Enter | Left | Right => {
                let item = *items.get(self.setting)?;
                match item {
                    Setting::Host if action == Enter => self.panel = Panel::Host,
                    Setting::Save if action == Enter => {
                        self.panel = Panel::Save;
                        self.mask_len = 0;
                    }
                    Setting::Shutdown if action == Enter => return self.handle(Shutdown),
                    Setting::Pause if action == Enter => return self.handle(Pause),
                    Setting::Retry if action == Enter => return self.handle(Retry),
                    _ => return self.change(item, action),
                }
            }
            _ => {}
        }
        None
    }

    fn change(&self, item: Setting, action: Action) -> Option<Control> {
        let mut settings: Settings = self.snapshot.settings.clone();
        let toggle = |value: bool| match action {
            Action::Left => false,
            Action::Right => true,
            _ => !value,
        };
        match item {
            Setting::Workers => {
                let max = self
                    .snapshot
                    .auto_capacity
                    .max(self.snapshot.capacity)
                    .min(MAX_WORKERS);
                settings.workers = match action {
                    Action::Left => settings.workers.saturating_sub(1).min(max),
                    Action::Right => settings.workers.saturating_add(1).min(max),
                    _ if settings.workers >= max => 0,
                    _ => settings.workers + 1,
                };
            }
            Setting::Sound => settings.sound = toggle(settings.sound),
            Setting::Compact => settings.compact = toggle(settings.compact),
            Setting::Motion => settings.reduce_motion = toggle(settings.reduce_motion),
            Setting::History => settings.keep_history = toggle(settings.keep_history),
            _ => return None,
        }
        (settings != self.snapshot.settings).then_some(Control::Apply { settings })
    }
}
