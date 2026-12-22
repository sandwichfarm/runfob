//! Content assertions on the same display list that is sent to the rasterizer.
//! The integration tests independently verify the public RGBA surface.

#[path = "../examples/support/mod.rs"]
mod support;

use super::{Renderer, scene::*, typeface::*, widgets::*};
use runfob_ui::*;

fn contents(scene: &Scene) -> Vec<&str> {
    scene
        .bands
        .iter()
        .flatten()
        .filter_map(|cmd| match cmd {
            Draw::Text(_, _, _, s) => Some(s.as_str()),
            _ => None,
        })
        .collect()
}

fn visible(scene: &Scene, wanted: &[&str]) {
    let labels = contents(scene);
    for s in wanted {
        assert!(labels.contains(s), "missing {s:?} in {labels:?}");
    }
}

fn curves(scene: &Scene) -> usize {
    scene
        .bands
        .iter()
        .flatten()
        .filter(|cmd| matches!(cmd, Draw::Plot(..)))
        .count()
}

#[test]
fn fictional_data_passes_live_validation() {
    let ui = support::sample();
    for run in &ui.snapshot.runs {
        run.validate().unwrap();
    }
    assert_eq!(
        ui.summary(),
        Summary {
            total: 24,
            passed: 21,
            failed: 2,
            canceled: 1,
            skipped: 0,
            unknown: 0,
            median: 143,
            seconds: 4340,
            rate: Some(88)
        }
    );
}

#[test]
fn live_and_reduced_motion_present_the_same_current_metrics() {
    let r = Renderer::new(1190, 685).unwrap();
    let mut ui = support::sample();
    let current = [
        "37", "8.4", "19.7", "4.8", "84%", "62%", "2.3", "00:05:48", "00:02:16", "88%", "02:23",
    ];
    let normal = r.layout(&ui);
    visible(&normal, &current);
    assert_eq!(curves(&normal), 3);
    ui.snapshot.settings.reduce_motion = true;
    let still = r.layout(&ui);
    assert_eq!(curves(&still), 0);
    visible(&still, &current);
    visible(&still, &["Recent peak  85%"]);
    ui.snapshot.settings.sound = true;
    ui.snapshot.settings.compact = true;
    ui.snapshot.system.memory_pressure = true;
    ui.snapshot.system.effective_cpus = 3.5;
    ui.snapshot.mode = BootMode::Ram;
    ui.snapshot.paused = true;
    ui.gamepad = true;
    let paused = r.layout(&ui);
    visible(
        &paused,
        &[
            "Paused",
            "3.5 cores",
            "Memory pressure",
            "RAM · Keep USB attached",
            "D-pad",
            "A",
            "Y",
            "Start",
        ],
    );
    ui.snapshot.detached = true;
    ui.snapshot.stopping = true;
    ui.gamepad = false;
    visible(
        &r.layout(&ui),
        &["RAM · USB safe to remove", "Stopping", "Resume"],
    );
    ui.snapshot.mode = BootMode::Safe;
    visible(&r.layout(&ui), &["Safe graphics · Keep USB attached"]);
}

#[test]
fn absent_data_stays_distinct_from_zero() {
    let r = Renderer::new(800, 600).unwrap();
    let mut ui = Ui::default();
    let empty = r.layout(&ui);
    visible(
        &empty,
        &[
            "No target",
            "Offline",
            "Unavailable",
            "Waiting for a network connection",
            "No address",
            NA,
        ],
    );
    assert_eq!(curves(&empty), 0);
    ui.panel = Panel::Worker;
    visible(&r.layout(&ui), &["Worker is no longer available."]);
    ui.panel = Panel::Host;
    visible(
        &r.layout(&ui),
        &["System information unavailable", "CPU cores", NA],
    );
    ui.panel = Panel::None;
    ui.screen = Screen::Report;
    visible(
        &r.layout(&ui),
        &[
            "No matching jobs",
            "Completed jobs appear here after the worker finishes.",
        ],
    );
    ui.period = Period::Saved;
    visible(
        &r.layout(&ui),
        &[
            "Saved boots",
            "Saved summaries appear here when encrypted history is available.",
        ],
    );
    ui.period = Period::All;
    visible(&r.layout(&ui), &["Current and saved jobs"]);
    ui = support::sample();
    ui.screen = Screen::Runs;
    ui.outcome = Some(Outcome::Unknown);
    visible(
        &r.layout(&ui),
        &["Change the result filter to see other outcomes."],
    );
    assert_eq!(percent(None), NA);
    assert_eq!(percent(Some(f64::NAN)), NA);
    assert_eq!(percent(Some(0.)), "0%");
    assert_eq!(memory(None), NA);
    assert_eq!(memory(Some(16 * 1024 * 1024)), "16 MiB");
    assert_eq!(transfer(Some(8192)), "8 KiB");
    assert_eq!(transfer(Some(2 * 1024 * 1024 * 1024)), "2.0 GiB");
}

#[test]
fn empty_table_explains_the_current_state_instead_of_the_worker_ceiling() {
    let r = Renderer::new(800, 600).unwrap();
    let mut ui = support::sample();
    ui.snapshot.workers.clear();
    ui.snapshot.limit_reason = "CPU + memory".into();
    let check = |ui: &Ui, expected: &[&str]| {
        let scene = r.layout(ui);
        visible(&scene, expected);
        assert!(!contents(&scene).contains(&"CPU + memory"));
    };
    check(&ui, &["Preparing workers"]);
    ui.snapshot.online = false;
    check(
        &ui,
        &[
            "Waiting for GitHub",
            "If the connection stalls, press X to retry.",
        ],
    );
    ui.gamepad = true;
    check(
        &ui,
        &["If the connection stalls, press Start and select Retry connection."],
    );
    ui.snapshot.system.gateway.clear();
    check(&ui, &["Waiting for a network connection"]);
    ui.snapshot.paused = true;
    check(
        &ui,
        &["Intake paused", "Press Start and select Resume intake."],
    );
    ui.gamepad = false;
    check(&ui, &["Intake paused", "Press P to resume taking jobs."]);
    ui.snapshot.stopping = true;
    check(&ui, &["Shutting down"]);

    ui.snapshot.stopping = false;
    ui.snapshot.paused = false;
    ui.snapshot.system.gateway = "192.168.1.1".into();
    ui.snapshot.system.memory_pressure = true;
    check(&ui, &["Waiting for free memory"]);
    ui.snapshot.system.memory_pressure = false;
    ui.snapshot.capacity = 0;
    check(&ui, &["Not enough resources for a worker"]);
    ui.snapshot.limit_reason = "checking host".into();
    check(&ui, &["Preparing workers"]);
}

#[test]
fn runs_counts_use_the_filtered_page_and_unfiltered_summary_independently() {
    let r = Renderer::new(1280, 800).unwrap();
    let mut ui = support::sample();
    ui.screen = Screen::Runs;
    visible(&r.layout(&ui), &["1–5 of 24 jobs", "job runs"]);
    ui.outcome = Some(Outcome::Canceled);
    visible(&r.layout(&ui), &["1 job", "job runs"]);
    ui.snapshot.runs.truncate(1);
    ui.outcome = Some(Outcome::Unknown);
    visible(&r.layout(&ui), &["0 jobs", "job run"]);
    ui.outcome = None;
    visible(&r.layout(&ui), &["1 job", "job run"]);
}

#[test]
fn worker_focus_scrolls_through_all_slots_and_states() {
    use WorkerState::*;
    let r = Renderer::new(1280, 720).unwrap();
    let mut ui = support::sample();
    let states = [
        Offline,
        Preparing,
        Registering,
        Idle,
        Running,
        Draining,
        Paused,
        Blocked,
        Cleaning,
    ];
    ui.snapshot.workers = states
        .iter()
        .enumerate()
        .map(|(i, &state)| Worker {
            slot: (i + 1) as u8,
            state,
            runner_name: format!("worker-{i}"),
            ..Default::default()
        })
        .collect();
    for (i, &state) in states.iter().enumerate() {
        ui.worker = i;
        ui.panel = Panel::None;
        let scene = r.layout(&ui);
        visible(&scene, &[status(state).0]);
        ui.panel = Panel::Worker;
        let drawer = r.layout(&ui);
        visible(&drawer, &["Runner", &format!("worker-{i}")]);
    }
    visible(
        &r.layout(&ui),
        &[
            "7–9 of 9",
            "No completed jobs this boot",
            "No new jobs will start here.",
        ],
    );
    ui.worker = 3;
    visible(&r.layout(&ui), &["Registered and listening for one job."]);
    ui = support::sample();
    ui.snapshot.runs.truncate(1);
    ui.snapshot.runs[0].outcome = Outcome::Unknown;
    ui.panel = Panel::Worker;
    visible(
        &r.layout(&ui),
        &[
            "run",
            "1 unknown",
            "CPU · quota",
            "191 MiB ↓  14 MiB ↑",
            "This workspace will be cleared when the job ends.",
        ],
    );
}

#[test]
fn drawer_state_tracks_persistence_controls_and_controller_hints() {
    let r = Renderer::new(800, 600).unwrap();
    let mut ui = support::sample();
    ui.panel = Panel::Settings;
    visible(&r.layout(&ui), &["Auto", "Pause intake"]);
    ui.snapshot.settings.workers = ui.snapshot.capacity;
    visible(&r.layout(&ui), &["3"]);
    ui.gamepad = true;
    ui.snapshot.settings = Settings {
        sound: true,
        compact: true,
        reduce_motion: true,
        keep_history: true,
        workers: 2,
    };
    ui.snapshot.paused = true;
    ui.snapshot.message = "Saved on USB".into();
    ui.notice = "Passphrase required".into();
    ui.panel = Panel::Settings;
    for (i, item) in ui.settings().iter().enumerate() {
        ui.setting = i;
        let scene = r.layout(&ui);
        assert!(scene.overlay);
        assert!(!contents(&scene).contains(&"Saved on USB"));
        let name = if *item == Setting::Pause {
            "Resume intake"
        } else {
            item.label()
        };
        visible(&scene, &[name, "B", "Passphrase required"]);
    }
    ui.snapshot.detached = true;
    ui.notice.clear();
    ui.setting = 0;
    let detached = r.layout(&ui);
    visible(
        &detached,
        &[
            "Saved on USB",
            "Session only. The encrypted USB is detached.",
        ],
    );
    for hidden in ["Save defaults", "Keep run history on USB"] {
        assert!(!contents(&detached).contains(&hidden));
    }
    ui.panel = Panel::Host;
    visible(
        &r.layout(&ui),
        &["192.168.1.1", "7.6 / 16 GiB", "3 of 3 detected", "02:20:00"],
    );
    ui.panel = Panel::Shutdown;
    visible(
        &r.layout(&ui),
        &[
            "Cancel",
            "A",
            "Confirm",
            "Stop taking jobs and wait for 2 active jobs",
        ],
    );
    ui.snapshot.workers.truncate(1);
    ui.shutdown_confirm = true;
    visible(
        &r.layout(&ui),
        &["Stop taking jobs and wait for 1 active job"],
    );
    ui.snapshot.workers[0].state = WorkerState::Idle;
    let shutdown = r.layout(&ui);
    visible(
        &shutdown,
        &[
            "No jobs are running.",
            "runfob will clear temporary workspaces",
        ],
    );
    assert!(
        !contents(&shutdown)
            .iter()
            .any(|text| text.contains("wait for 0"))
    );
    ui.panel = Panel::Save;
    ui.mask_len = usize::MAX;
    let prompt = r.layout(&ui);
    visible(&prompt, &["Esc", "Enter", "Unlock and save"]);
    ui.mask_len = 20;
    assert!(prompt == r.layout(&ui));
}

#[test]
fn partial_measurements_leave_real_gaps_in_timed_plots() {
    let mut scene = Scene::default();
    scene.band(0., 100., BG);
    let trace = vec![
        (0, Some(0.)),
        (2, Some(100.)),
        (4, None),
        (6, Some(20.)),
        (8, Some(15.)),
        (20, Some(10.)),
        (22, Some(50.)),
        (24, Some(f64::NAN)),
        (26, Some(18.)),
    ];
    scene.trace(
        [0., 0., 260., 100.],
        &trace,
        (0, 26),
        100.,
        ORANGE,
        Curve::Line,
    );
    let cmds = &scene.bands[0];
    assert_eq!(curves(&scene), 3);
    assert!(matches!(&cmds[1], Draw::Plot(p,ORANGE,Curve::Line) if p == &[[0.,100.],[20.,0.]]));
    assert!(matches!(&cmds[2], Draw::Plot(p,ORANGE,Curve::Line) if p[0][0] == 60.));
    assert!(matches!(&cmds[3], Draw::Plot(p,ORANGE,Curve::Line) if p[0][0] == 200.));
    assert!(matches!(cmds[4], Draw::Fill(_, _, ORANGE)));
}

#[test]
fn inspect_step_and_compare_across_metrics() {
    use Action::*;
    let r = Renderer::new(1190, 716).unwrap();
    let mut ui = support::sample();
    for action in [Runs, Down, Enter, Up, Right, Chart] {
        ui.handle(action);
    }
    let scene = r.layout(&ui);
    visible(
        &scene,
        &[
            "#1846",
            "Run tests",
            "01:21",
            "02:42",
            "04:03",
            "Memory",
            "#1843",
            "00:42 slower than #1843",
            "vs 1.7 GiB",
        ],
    );
    // The current area, comparison line and dashed comparison legend.
    assert_eq!(curves(&scene), 3);
    assert!(
        scene
            .bands
            .iter()
            .flatten()
            .any(|cmd| { matches!(cmd, Draw::Plot(points,_,Curve::Dashed) if points.len()>2) })
    );
    for m in [Metric::Cpu, Metric::Memory, Metric::Received, Metric::Sent] {
        ui.metric = m;
        visible(&r.layout(&ui), &[m.label(), "Hide comparison"]);
    }
    ui.snapshot.runs[4].steps.clear();
    visible(&r.layout(&ui), &["No matching samples"]);
    ui.snapshot.runs[1].samples.clear();
    visible(&r.layout(&ui), &["No samples in this interval"]);
    ui.snapshot.runs[1].job.run_id = 1234;
    ui.snapshot.runs[1].duration_secs = 201;
    ui.compare = false;
    visible(
        &r.layout(&ui),
        &[
            "Same duration as #1843",
            "GitHub #1234",
            "Compare with #1843",
        ],
    );
    ui.snapshot.runs[1].duration_secs = 198;
    visible(&r.layout(&ui), &["00:03 faster than #1843"]);
}

#[test]
fn long_histories_large_durations_missing_peaks_and_unverified_results() {
    let r = Renderer::new(1190, 706).unwrap();
    let mut ui = support::sample();
    ui.snapshot.runs.clear();
    for id in 1..=100 {
        ui.snapshot.runs.push(Run {
            id,
            boot_id: ui.snapshot.boot_id.clone(),
            slot: 1,
            duration_secs: 4300,
            started: if id == 98 { 100 } else { 0 },
            outcome: if id % 2 == 0 {
                Outcome::Unknown
            } else {
                Outcome::Skipped
            },
            ..Default::default()
        });
    }
    ui.screen = Screen::Runs;
    ui.peak = true;
    ui.slot = Some(1);
    ui.outcome = Some(Outcome::Unknown);
    visible(
        &r.layout(&ui),
        &[
            "Last 96 · oldest → newest",
            "Unknown",
            "Peak memory",
            "01:11:40",
            "worker 01",
            NA,
        ],
    );
    ui.peak = false;
    ui.outcome = Some(Outcome::Skipped);
    visible(&r.layout(&ui), &["Skipped"]);
    ui.screen = Screen::Report;
    visible(
        &r.layout(&ui),
        &["No earlier match", "No verified step timings."],
    );
    assert!(
        contents(&r.layout(&ui))
            .iter()
            .any(|s| s.contains("Time unavailable"))
    );
    let last = ui.current_run().unwrap().id;
    let job = ui.snapshot.runs.iter_mut().find(|r| r.id == last).unwrap();
    job.steps = (1..=100)
        .map(|i| Step {
            name: format!("Step {i}"),
            duration_secs: 4000,
            ..Default::default()
        })
        .collect();
    job.samples = vec![Sample {
        elapsed_secs: 1,
        rx_bps: Some(4096),
        tx_bps: Some(256),
        ..Default::default()
    }];
    ui.metric = Metric::Received;
    visible(&r.layout(&ui), &["4.0 KiB/s"]);
    ui.metric = Metric::Sent;
    visible(&r.layout(&ui), &["256 B/s"]);
    ui.snapshot
        .runs
        .iter_mut()
        .find(|r| r.id == last)
        .unwrap()
        .samples[0]
        .tx_bps = Some(4_194_304);
    visible(&r.layout(&ui), &["4.0 MiB/s"]);
    ui.step = Some(99);
    visible(&r.layout(&ui), &["Step 100", "01:06:40"]);
    ui.snapshot
        .runs
        .iter_mut()
        .for_each(|r| r.boot_id = "earlier".to_owned());
    ui.period = Period::Saved;
    assert!(
        contents(&r.layout(&ui))
            .iter()
            .any(|s| s.starts_with("Saved boot ·"))
    );
}

#[test]
fn units_adapt_to_slow_and_fast_links_and_high_capacity_hosts() {
    let r = Renderer::new(1280, 720).unwrap();
    let mut ui = support::sample();
    for (rx, tx, unit, value) in [
        (12, 0, "B/s", "12"),
        (150000, 1, "kB/s", "<0.1"),
        (2_000_000_000, 1, "GB/s", "2.0"),
    ] {
        ui.snapshot.system.rx_bps = Some(rx);
        ui.snapshot.system.tx_bps = Some(tx);
        visible(&r.layout(&ui), &[unit, value]);
    }
    ui.snapshot.system.rx_bps = Some(100_000_000_000_000);
    ui.snapshot.system.tx_bps = Some(10_000_000_000);
    ui.snapshot.system.memory_bytes = 100_000 * 1024 * 1024 * 1024;
    ui.snapshot.system.available_bytes = 0;
    visible(&r.layout(&ui), &["100000", "GB/s"]);
}

#[test]
fn zero_area_shapes_never_create_stray_pixels() {
    assert!(super::raster::Raster::new(0, 0).is_err());
    let mut renderer = Renderer::new(640, 480).unwrap();
    let ui = support::sample();
    let original = renderer.render(&ui).to_vec();
    let mut scene = renderer.layout(&ui);
    scene.round([1., 1., 0., 12.], 3., ORANGE);
    scene.rect([1., 1., 7., 0.], MINT);
    assert!(renderer.raster.paint(scene) == original);
}

#[test]
fn single_line_labels_are_bounded_and_directional_controls_are_removed() {
    let face = label(15);
    assert_eq!(face.fit("foo\u{202e}\nbar\u{2069}🦀", 200.).0, "foo bar?");
    let (text, width) = face.fit(&"é".repeat(5000), 70.);
    assert!(text.ends_with('…') && width <= 70.);
    assert_eq!(face.fit("x", 1.), (String::new(), 0.));
    let mut cache = Glyphs::default();
    let mut frame = tiny_skia::Pixmap::new(20, 20).unwrap();
    let alphabet: String = (' '..='~').collect();
    for n in 10..35 {
        cache.draw(&mut frame, [-4., 1.], 1., mono(n), TEXT, &alphabet);
    }
}

fn assert_text_layout(scene: &Scene) {
    for band in &scene.bands {
        let mut seen: Vec<(f32, f32, f32, &str)> = Vec::new();
        for cmd in band {
            if let Draw::Text([x, y], font, _, s) = cmd {
                let left = *x;
                let right = left + font.width(s);
                assert!(
                    left >= -0.01 && right <= W + 0.01 && *y >= 0. && *y <= scene.height,
                    "out of bounds {s:?} at {x},{y}"
                );
                assert!(!s.ends_with('…'), "truncated fixed label {s:?} at {x},{y}");
                for &(l, r, center, previous) in &seen {
                    if (*y - center).abs() < 4.0 {
                        assert!(
                            left >= r - 0.1 || right <= l + 0.1,
                            "overlap {previous:?} {l}..{r} and {s:?} {left}..{right} at {y}"
                        );
                    }
                }
                seen.push((left, right, *y, s));
            }
        }
    }
}

#[test]
fn fixed_labels_do_not_overlap_at_any_input_or_layout_breakpoint() {
    let mut ui = support::sample();
    for (w, h) in [
        (640, 480),
        (800, 600),
        (1024, 768),
        (1280, 720),
        (1366, 768),
        (2560, 1080),
    ] {
        let r = Renderer::new(w, h).unwrap();
        for gamepad in [false, true] {
            ui.gamepad = gamepad;
            for screen in [Screen::Workers, Screen::Runs, Screen::Report] {
                ui.screen = screen;
                for panel in [
                    Panel::None,
                    Panel::Worker,
                    Panel::Host,
                    Panel::Settings,
                    Panel::Shutdown,
                    Panel::Save,
                ] {
                    ui.panel = panel;
                    assert_text_layout(&r.layout(&ui));
                }
            }
        }
    }
}

#[test]
fn operator_can_distinguish_repos_boot_dates_and_long_runner_ids() {
    let r = Renderer::new(1190, 706).unwrap();
    let mut ui = support::sample();
    ui.snapshot.target = "orchard".to_owned();
    visible(&r.layout(&ui), &["orchard/api · Release / main"]);
    ui.screen = Screen::Runs;
    ui.period = Period::Saved;
    ui.snapshot.runs[24].id = u64::MAX;
    visible(
        &r.layout(&ui),
        &[
            "2025-12-31",
            "orchard/api · Checks · feat/cache",
            "#…551615",
        ],
    );
    ui.screen = Screen::Report;
    let report = r.layout(&ui);
    visible(&report, &["#18446744073709551615", "orchard/api"]);
    assert!(
        contents(&report)
            .iter()
            .any(|s| s.starts_with("Saved boot · 2025-12-31"))
    );
    assert_eq!(utc_date(u64::MAX), NA);
}

#[test]
fn spare_rows_show_the_selected_workers_counters_without_an_overlay() {
    let r = Renderer::new(1280, 720).unwrap();
    let mut ui = support::sample();
    ui.snapshot.workers.truncate(2);
    ui.worker = 1;
    let scene = r.layout(&ui);
    visible(
        &scene,
        &["Worker 02", "68 MiB", "4 MiB", "0.6 GiB", "8 · 63% passed"],
    );
    assert_text_layout(&scene);
    ui.snapshot.workers.truncate(1);
    ui.worker = 0;
    ui.snapshot.runs.clear();
    let scene = r.layout(&ui);
    visible(
        &scene,
        &["Worker 01", "191 MiB", "14 MiB", "1.1 GiB", "No jobs yet"],
    );
    assert_text_layout(&scene);
}

#[test]
fn history_sort_filters_and_dates_fit_small_gamepad_displays() {
    let r = Renderer::new(640, 480).unwrap();
    let mut ui = support::sample();
    ui.gamepad = true;
    ui.screen = Screen::Runs;
    for order in [Order::Newest, Order::Duration, Order::Memory] {
        ui.order = order;
        for period in [Period::Current, Period::Saved, Period::All] {
            ui.period = period;
            assert_text_layout(&r.layout(&ui));
        }
    }
}

#[test]
fn short_traces_and_disappearing_workers_leave_no_invented_history() {
    let r = Renderer::new(1190, 685).unwrap();
    let mut ui = support::sample();
    ui.snapshot.workers.truncate(1);
    ui.worker = 2;
    ui.snapshot.system.samples.truncate(2);
    ui.snapshot.system.samples[1].elapsed_secs = 60;
    let scene = r.layout(&ui);
    assert_eq!(curves(&scene), 0);
    assert!(!contents(&scene).contains(&"Runs this boot"));
    ui.refresh(ui.snapshot.clone());
    visible(&r.layout(&ui), &["Runs this boot"]);
}

#[test]
fn notices_keep_boot_safety_and_keyboard_controls_visible() {
    let r = Renderer::new(640, 480).unwrap();
    let mut ui = support::sample();
    ui.snapshot.message = "Saving to USB…".to_owned();
    ui.notice = "Passphrase required".to_owned();
    let scene = r.layout(&ui);
    visible(
        &scene,
        &[
            "Enter",
            "Inspect",
            "USB · Keep attached",
            "Passphrase required",
        ],
    );
    assert!(!contents(&scene).contains(&"Saving to USB…"));
    assert_text_layout(&scene);
    let text = "é".repeat(90);
    let limit = body(14).first_line(&text, 100.);
    assert!(text.is_char_boundary(limit));
    assert!(limit > 0 && limit < text.len());
}
