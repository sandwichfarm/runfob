//! Linux VT renderer. The console owns terminal modes, input and side effects.
//! Every view is derived exclusively from the current shared UI snapshot.
#![forbid(unsafe_code)]

mod history;
mod panels;
mod vt;
mod workers;

use ratatui::{
    Frame,
    style::{Color, Style},
};
use runfob_ui::{BootMode, Panel, Screen, Ui};
use vt::{BAD, Console, GOOD, KEY, LABEL, TEXT, name};

/// Draw one frame using printable ASCII and the base ANSI palette only.
pub fn render(frame: &mut Frame<'_>, ui: &Ui) {
    let area = frame.area();
    let buffer = frame.buffer_mut();
    buffer.set_style(area, Style::new().fg(TEXT).bg(Color::Black));
    let mut vt = Console::new(buffer, area, ui.snapshot.settings.compact);
    if vt.w < 40 || vt.h < 12 {
        vt.line(0, "runfob / resize to 40x12", KEY);
        vt.line(1, drive(ui), TEXT);
        vt.line(2, "Esc Back", TEXT);
        return;
    }
    header(&mut vt, ui);
    footer(&mut vt, ui);
    match ui.panel {
        Panel::None => match ui.screen {
            Screen::Workers => workers::dashboard(&mut vt, ui),
            Screen::Runs => history::runs(&mut vt, ui),
            Screen::Report => history::report(&mut vt, ui),
        },
        Panel::Worker => workers::detail(&mut vt, ui),
        Panel::Settings => panels::settings(&mut vt, ui),
        Panel::Host => panels::host(&mut vt, ui),
        Panel::Save => panels::save(&mut vt, ui),
        Panel::Shutdown => panels::shutdown(&mut vt, ui),
    }
}

fn drive(ui: &Ui) -> &'static str {
    match (ui.snapshot.mode, ui.snapshot.detached) {
        (BootMode::Ram, true) => "RAM / USB safe to remove",
        (BootMode::Ram, false) => "RAM / keep USB connected",
        _ => "USB / keep connected",
    }
}

fn header(vt: &mut Console<'_>, ui: &Ui) {
    let s = &ui.snapshot;
    let (state, color) = if s.stopping {
        ("Draining to power off", KEY)
    } else if s.paused {
        ("Intake paused", KEY)
    } else if !s.online {
        ("GitHub offline", BAD)
    } else {
        ("GitHub online", GOOD)
    };
    vt.pair(0, "runfob / safe graphics", state, color);
    vt.put(0, 0, 6, "runfob", KEY);
    if vt.top == 4 {
        vt.rule(1, '=');
    }
    vt.pair(
        if vt.top == 4 { 2 } else { 1 },
        &name(&s.target, vt.w),
        drive(ui),
        TEXT,
    );
}

fn footer(vt: &mut Console<'_>, ui: &Ui) {
    let (main, extra) = hints(ui, vt.w < 68);
    if vt.h >= 20 {
        vt.rule(vt.h - 3, '-');
        vt.line(vt.h - 2, extra, LABEL);
    } else if !extra.is_empty() {
        vt.line(vt.h - 2, extra, LABEL);
    }
    vt.line(vt.h - 1, main, KEY);
    let note = if !ui.notice.is_empty() {
        &ui.notice
    } else if ui.snapshot.system.memory_pressure {
        "Memory pressure / check worker capacity"
    } else {
        &ui.snapshot.message
    };
    if !note.is_empty() {
        vt.end -= 1;
        vt.line(vt.end, note, KEY);
    }
}

fn hints(ui: &Ui, narrow: bool) -> (&'static str, &'static str) {
    match (ui.panel, ui.screen, ui.gamepad) {
        (Panel::Shutdown, _, true) => ("D-pad Select  A Confirm  B Cancel", ""),
        (Panel::Shutdown, _, false) => ("Arrows Select  Enter Confirm  Esc Cancel", ""),
        (Panel::Settings, _, true) => ("D-pad Select/change  A Open  B Back", ""),
        (Panel::Settings, _, false) => ("Up/Dn Move  L/R Change  Enter  Esc Back", ""),
        (Panel::Host, _, true) => ("B Back", ""),
        (Panel::Host, _, false) => ("Esc Back", ""),
        (Panel::Worker, _, true) => ("D-pad Move  A Worker runs  B Back", ""),
        (Panel::Worker, _, false) => ("Arrows Move  Enter Worker runs  Esc Back", ""),
        (Panel::None, Screen::Workers, true) => ("D-pad Move  A Open  Y Runs", "Start Settings"),
        (Panel::None, Screen::Workers, false) if narrow => (
            "Up/Dn Move  Enter Open  R Runs  S Set",
            "H Host  P Pause  M Sound  Q Power",
        ),
        (Panel::None, Screen::Workers, false) => (
            "[Up/Down] Select  [Enter] Open  [R] Runs  [S] Settings  [H] Host",
            "[P] Pause/resume  [M] Sound  [X] Retry  [Q] Power",
        ),
        (Panel::None, Screen::Runs, true) => (
            "D-pad Move/filter  A Open  B Back",
            "LB Slot  RB Boot  Select Sort  X Chart",
        ),
        (Panel::None, Screen::Runs, false) if narrow => (
            "Up/Dn Move  L/R Filter  Enter  Esc Back",
            "W Slot  T Boot  O Sort  C Chart",
        ),
        (Panel::None, Screen::Runs, false) => (
            "[Up/Down] Move  [Left/Right] Filter  [Enter] Report  [Esc] Back",
            "[W] Worker  [T] Boot  [O] Sort  [C] Chart  [PgUp/PgDn] Page",
        ),
        (Panel::None, Screen::Report, true) => ("D-pad Step/metric  X Compare  B Back", ""),
        (Panel::None, Screen::Report, false) if narrow => {
            ("Up/Dn Step  L/R Metric  C Compare  Esc", "")
        }
        (Panel::None, Screen::Report, false) => (
            "[Up/Down] Step  [Left/Right] Metric  [C] Compare  [Esc] Back",
            "",
        ),
        (Panel::Save, _, _) => ("Enter Save  Esc Cancel", "Keyboard only / type passphrase"),
    }
}
