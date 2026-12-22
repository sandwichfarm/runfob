use ratatui::{Terminal, backend::TestBackend, style::Color};
use runfob_tui::render;
use runfob_ui::*;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn snapshot() -> Ui {
    let build = Job {
        repo: "orchard/api".into(),
        run_id: 9021,
        attempt: 2,
        name: "Build Linux x64".into(),
        workflow: "Release".into(),
        git_ref: "main".into(),
        commit: "8395f2a".into(),
        ..Job::default()
    };
    let tests = Job {
        name: "Integration tests".into(),
        workflow: "Checks".into(),
        git_ref: "feat/cache".into(),
        ..build.clone()
    };
    let mut runs = Vec::new();
    for (index, outcome) in [
        Outcome::Passed,
        Outcome::Failed,
        Outcome::Canceled,
        Outcome::Unknown,
        Outcome::Skipped,
        Outcome::Passed,
    ]
    .into_iter()
    .enumerate()
    {
        let duration_secs = 60 + index as u32 * 5;
        let samples = (0..duration_secs)
            .map(|elapsed_secs| {
                let value = (elapsed_secs * 13 + index as u32 * 7) % 181;
                Sample {
                    elapsed_secs,
                    cpu_pct: (elapsed_secs != 20).then_some(f64::from(value)),
                    memory_bytes: Some(u64::from(value) * MIB),
                    rx_bps: Some(u64::from(value) * 1024),
                    tx_bps: Some(u64::from(value)),
                }
            })
            .collect();
        runs.push(Run {
            id: 1847 - index as u64,
            boot_id: if index == 5 { "saved" } else { "current" }.into(),
            slot: 1 + index as u8 % 3,
            job: if index == 1 {
                tests.clone()
            } else {
                build.clone()
            },
            started: 65705 - 300 * index as u64,
            duration_secs,
            outcome,
            avg_cpu_pct: Some(90.0),
            peak_memory_bytes: Some(2 * GIB),
            rx_bytes: Some(154 * MIB),
            tx_bytes: Some(38 * MIB),
            steps: vec![
                Step {
                    name: "Check out".into(),
                    start_secs: 0,
                    duration_secs: 12,
                    outcome: Outcome::Passed,
                },
                Step {
                    name: "Build".into(),
                    start_secs: 12,
                    duration_secs: duration_secs - 12,
                    outcome,
                },
            ],
            samples,
        })
    }
    Ui::new(Snapshot {
        target: "orchard/api".into(),
        boot_id: "current".into(),
        mode: BootMode::Safe,
        online: true,
        capacity: 3,
        auto_capacity: 3,
        limit_reason: "RAM".into(),
        tools: vec!["node".into(), "python".into(), "rust".into()],
        labels: vec!["linux".into(), "x64".into()],
        system: System {
            model: "Example CPU".into(),
            effective_cpus: 8.0,
            cpu_pct: Some(41.0),
            memory_bytes: 16 * GIB,
            available_bytes: 7782 * MIB,
            scratch_bytes: 8 * GIB,
            scratch_free_bytes: 7 * GIB,
            interface: "enp1s0".into(),
            address: "192.0.2.10".into(),
            gateway: "192.0.2.1".into(),
            rx_bps: Some(19_700_000),
            tx_bps: Some(4_800_000),
            uptime_secs: 7654,
            ..System::default()
        },
        workers: vec![
            Worker {
                slot: 1,
                runner_name: "rf-01".into(),
                state: WorkerState::Running,
                job: Some(build),
                elapsed_secs: 348,
                cpu_pct: Some(168.0),
                memory_bytes: Some(2355 * MIB),
                scratch_bytes: Some(128 * MIB),
                rx_bytes: Some(45 * MIB),
                tx_bytes: Some(1024),
                note: "Compiling dependencies".into(),
                ..Worker::default()
            },
            Worker {
                slot: 2,
                state: WorkerState::Running,
                job: Some(tests),
                elapsed_secs: 136,
                cpu_pct: Some(123.0),
                memory_bytes: Some(1638 * MIB),
                ..Worker::default()
            },
            Worker {
                slot: 3,
                state: WorkerState::Idle,
                cpu_pct: Some(0.0),
                memory_bytes: Some(205 * MIB),
                ..Worker::default()
            },
        ],
        runs,
        ..Snapshot::default()
    })
}

/// The Linux fallback uses only printable ASCII and the base foregrounds.
/// Also check the reverse-color row so plain-text snapshots cannot hide a lost focus.
fn screen(ui: &Ui, w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|frame| render(frame, ui)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut lines = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            let cell = &buffer[(x, y)];
            assert!(matches!(
                cell.fg,
                Color::Black
                    | Color::Gray
                    | Color::Cyan
                    | Color::Yellow
                    | Color::Red
                    | Color::Green
            ));
            assert!(matches!(cell.bg, Color::Black | Color::Yellow));
            assert!(cell.modifier.is_empty());
            assert!(cell.symbol().bytes().all(|c| (32..127).contains(&c)));
            if cell.bg == Color::Yellow {
                assert_eq!(cell.fg, Color::Black);
            }
            line.push_str(cell.symbol());
        }
        lines.push_str(line.trim_end());
        lines.push('\n');
    }
    lines
}

fn full(ui: &Ui) -> String {
    screen(ui, 80, 24)
}

fn golden(name: &str, text: String) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(format!("{name}.txt"));
    let expected = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    assert_eq!(text, expected, "{name}");
}

#[test]
fn vt_snapshots() {
    let mut ui = snapshot();
    golden("workers", full(&ui));
    golden("compact", screen(&ui, 40, 12));
    for (panel, name) in [
        (Panel::Worker, "worker"),
        (Panel::Host, "host"),
        (Panel::Settings, "settings"),
        (Panel::Save, "save"),
        (Panel::Shutdown, "shutdown"),
    ] {
        ui.panel = panel;
        ui.mask_len = 7;
        golden(name, full(&ui));
    }
    ui.panel = Panel::None;
    ui.screen = Screen::Runs;
    golden("runs", full(&ui));
    ui.screen = Screen::Report;
    ui.step = Some(1);
    ui.compare = true;
    golden("report", full(&ui));
    ui.gamepad = true;
    golden("gamepad", screen(&ui, 54, 16));
}

#[test]
fn no_untrusted_text_can_escape_a_terminal_field() {
    let mut ui = snapshot();
    let label = format!(
        "a\x1b[2J\u{202e}b\n\r\x7f\u{80}\u{1f4a1}{}",
        "x".repeat(100_000)
    );
    ui.snapshot.target = label.clone();
    ui.snapshot.workers[0].job.as_mut().unwrap().name = label.clone();
    ui.snapshot.tools = vec![label.clone(), label.clone()];
    ui.snapshot.runs[0].job.name = label.clone();
    ui.snapshot.runs[0].steps[0].name = label.clone();
    ui.notice = label;
    for screen_id in [Screen::Workers, Screen::Runs, Screen::Report] {
        ui.screen = screen_id;
        let text = full(&ui);
        assert!(text.contains("a?[2J?b?????"));
        assert!(text.contains("USB / keep connected"));
        assert!(text.contains("~"));
        assert_eq!(text.lines().count(), 24);
        assert!(text.lines().all(|l| l.len() <= 80));
    }
}

#[test]
fn boot_removal_requires_ram_and_verified_detachment() {
    let mut ui = snapshot();
    for mode in [BootMode::Safe, BootMode::Usb, BootMode::Ram] {
        ui.snapshot.mode = mode;
        for detached in [false, true] {
            ui.snapshot.detached = detached;
            assert_eq!(
                full(&ui).contains("safe to remove"),
                mode == BootMode::Ram && detached
            );
            ui.panel = Panel::Settings;
            let settings = full(&ui);
            assert_eq!(settings.contains("Save defaults"), !detached);
            assert_eq!(settings.contains("Keep run history"), !detached);
            ui.panel = Panel::Save;
            ui.mask_len = usize::MAX;
            let unlock = full(&ui);
            assert_eq!(unlock.contains("Passphrase"), !detached);
            assert_eq!(unlock.matches('*').count(), if detached { 0 } else { 32 });
            ui.panel = Panel::None;
        }
    }
}

#[test]
fn safe_shutdown_and_notice_precedence() {
    let mut ui = snapshot();
    ui.panel = Panel::Shutdown;
    assert!(full(&ui).contains(">  Cancel"));
    ui.shutdown_confirm = true;
    assert!(full(&ui).contains(">  Drain and power off"));
    ui.snapshot.stopping = true;
    ui.snapshot.message = "Releasing listeners".into();
    assert!(full(&ui).contains("Draining to power off"));
    assert!(full(&ui).contains("Releasing listeners"));
    ui.snapshot.system.memory_pressure = true;
    assert!(full(&ui).contains("Memory pressure"));
    ui.notice = "Failed to save defaults".into();
    let text = full(&ui);
    assert!(!text.contains("Memory pressure"));
    assert!(!text.contains("Releasing listeners"));
    assert!(text.contains("Failed to save defaults"));
}

#[test]
fn all_worker_states_are_distinct_and_focus_survives_scrolling() {
    let mut ui = snapshot();
    ui.snapshot.workers.clear();
    assert!(full(&ui).contains("No workers registered"));
    for (state, label) in [
        (WorkerState::Blocked, "blocked"),
        (WorkerState::Cleaning, "cleaning"),
        (WorkerState::Paused, "paused"),
        (WorkerState::Preparing, "preparing"),
        (WorkerState::Registering, "registering"),
        (WorkerState::Idle, "idle"),
        (WorkerState::Offline, "offline"),
        (WorkerState::Running, "busy"),
        (WorkerState::Draining, "draining"),
    ] {
        ui.worker = ui.snapshot.workers.len();
        ui.snapshot.workers.push(Worker {
            slot: ui.worker as u8 + 1,
            state,
            ..Worker::default()
        });
        let line = screen(&ui, 40, 12)
            .lines()
            .find(|line| line.starts_with('>'))
            .unwrap()
            .to_string();
        assert!(line.contains(label), "{line}");
    }
    ui.panel = Panel::Worker;
    assert!(full(&ui).contains("Stops when the active job finishes"));
    ui.snapshot.workers.clear();
    assert!(full(&ui).contains("Worker no longer present"));
}

#[test]
fn settings_show_requested_limit_and_session_flags() {
    let mut ui = snapshot();
    ui.snapshot.settings = Settings {
        workers: 1,
        sound: true,
        compact: true,
        reduce_motion: true,
        keep_history: true,
    };
    ui.snapshot.capacity = 1;
    ui.snapshot.paused = true;
    ui.panel = Panel::Settings;
    for (index, setting) in ui.settings().iter().enumerate() {
        ui.setting = index;
        let text = full(&ui);
        assert!(text.contains("Intake paused"));
        assert!(text.contains(&format!(">  {}", setting.label())));
        assert_eq!(text.matches("[ on ]").count(), 5);
        assert!(text.contains("[ 1 / 3 ]"));
    }
    ui.panel = Panel::Host;
    assert!(full(&ui).contains("Keep on USB"));
    ui.panel = Panel::None;
    assert!(full(&ui).contains("0 requested"));
    ui.snapshot.paused = false;
    assert!(full(&ui).contains("1 requested"));
}

#[test]
fn all_history_filters_preserve_the_denominator() {
    let mut ui = snapshot();
    ui.screen = Screen::Runs;
    for (outcome, label) in [
        (Outcome::Passed, "passed"),
        (Outcome::Failed, "failed"),
        (Outcome::Skipped, "skipped"),
        (Outcome::Canceled, "canceled"),
        (Outcome::Unknown, "unknown"),
    ] {
        ui.outcome = Some(outcome);
        let text = full(&ui);
        assert!(text.contains("5 jobs / 20% passed"));
        assert!(text.contains("1 shown"));
        assert!(
            text.lines()
                .any(|line| line.starts_with('>') && line.contains(label))
        );
    }
    ui.outcome = None;
    ui.period = Period::Saved;
    ui.slot = Some(3);
    ui.peak = true;
    ui.order = Order::Memory;
    let text = full(&ui);
    for value in [
        "Saved boots",
        "1 job / 100% passed",
        "Slot 03",
        "Peak RAM",
        "Highest peak",
    ] {
        assert!(text.contains(value));
    }
    ui.slot = Some(9);
    assert!(full(&ui).contains("No completed jobs"));
    ui.period = Period::All;
    ui.slot = None;
    ui.order = Order::Duration;
    assert!(full(&ui).contains("Longest first"));
}

#[test]
fn report_gaps_and_comparisons_keep_unknowns_distinct_from_zero() {
    let mut ui = snapshot();
    ui.screen = Screen::Report;
    let now = full(&ui);
    assert!(now.contains(">  Whole job"));
    assert!(!now.contains("0-100%"));
    ui.compare = true;
    ui.step = Some(1);
    for metric in [Metric::Cpu, Metric::Memory, Metric::Received, Metric::Sent] {
        ui.metric = metric;
        let text = full(&ui);
        assert!(text.contains(metric.label()));
        assert!(text.contains("0-100% duration"));
        assert!(text.contains("#1845"));
    }
    ui.snapshot.runs[2].samples.clear();
    assert!(full(&ui).contains("Previous  [no samples]"));
    ui.snapshot.runs[2].steps.clear();
    assert!(full(&ui).contains("Previous run lacks this step"));
    ui.selected = 1;
    assert!(full(&ui).contains("No previous run"));
    ui.snapshot.runs[1].steps.clear();
    ui.step = None;
    assert!(full(&ui).contains("Step timings unavailable"));
    ui.snapshot.runs[1].samples.clear();
    assert!(full(&ui).contains("max -"));
    ui.snapshot.runs.clear();
    assert!(full(&ui).contains("Run no longer available"));
}

#[test]
fn unavailable_metrics_stay_unavailable() {
    let mut ui = Ui::default();
    let text = full(&ui);
    assert!(text.contains("GitHub offline"));
    assert!(text.contains("Down -"));
    ui.snapshot.system.cpu_pct = Some(f64::NAN);
    ui.snapshot.system.rx_bps = Some(1);
    ui.snapshot.system.tx_bps = Some(4_000);
    let text = full(&ui);
    assert!(!text.contains("NaN"));
    assert!(text.contains("Down 1 B/s"));
    assert!(text.contains("Up 4.0 kB/s"));
    ui.screen = Screen::Runs;
    ui.snapshot.runs.push(Run::default());
    let text = full(&ui);
    assert!(text.contains("--:--:--"));
    assert!(text.contains("unknown"));
    assert!(text.contains("Duration  [.]"));
    ui.screen = Screen::Workers;
    assert!(full(&ui).contains("1 run / 0% passed"));
    ui.panel = Panel::Worker;
    ui.snapshot.workers.push(Worker {
        job: Some(Job::default()),
        ..Worker::default()
    });
    assert!(full(&ui).contains("Run            unavailable"));
    ui.snapshot.workers[0].job.as_mut().unwrap().run_id = 12;
    assert!(full(&ui).contains("Run            #12\n"));
}

#[test]
fn all_layouts_survive_resizing_and_controller_changes() {
    let mut ui = snapshot();
    ui.notice = "Transient notice".into();
    ui.compare = true;
    for gamepad in [false, true] {
        ui.gamepad = gamepad;
        for (page, panel) in [
            (Screen::Workers, Panel::None),
            (Screen::Workers, Panel::Worker),
            (Screen::Workers, Panel::Settings),
            (Screen::Workers, Panel::Save),
            (Screen::Workers, Panel::Host),
            (Screen::Workers, Panel::Shutdown),
            (Screen::Runs, Panel::None),
            (Screen::Report, Panel::None),
        ] {
            ui.screen = page;
            ui.panel = panel;
            for (w, h) in [
                (1, 1),
                (39, 11),
                (40, 12),
                (50, 20),
                (68, 17),
                (72, 12),
                (80, 24),
                (130, 44),
            ] {
                let text = screen(&ui, w, h);
                assert_eq!(text.lines().count(), usize::from(h));
                if w >= 40 {
                    assert!(text.contains("Transient notice"));
                    assert!(text.contains("USB / keep connected"));
                    if gamepad && panel != Panel::Save {
                        assert!(!text.contains("Esc"));
                    }
                }
            }
        }
    }
}
