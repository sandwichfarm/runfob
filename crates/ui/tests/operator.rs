use runfob_ui::*;

fn job(id: u64, slot: u8, outcome: Outcome, duration_secs: u32) -> Run {
    Run {
        id,
        boot_id: "current".into(),
        started: id * 100,
        slot,
        outcome,
        duration_secs,
        job: Job {
            repo: "orchard/api".into(),
            name: "Build".into(),
            workflow: "CI".into(),
            git_ref: "main".into(),
            ..Job::default()
        },
        peak_memory_bytes: Some(50 - id),
        steps: ["Set up", "Run tests", "Run tests"]
            .iter()
            .enumerate()
            .map(|(i, name)| Step {
                name: (*name).into(),
                start_secs: 2 * i as u32,
                duration_secs: 2,
                outcome,
            })
            .collect(),
        samples: (0..=duration_secs)
            .map(|elapsed_secs| Sample {
                elapsed_secs,
                cpu_pct: (elapsed_secs != 3).then_some(f64::from(elapsed_secs) * 10.),
                memory_bytes: Some(123_456_789),
                rx_bps: Some(111),
                tx_bps: Some(333),
            })
            .collect(),
        ..Run::default()
    }
}

fn model() -> Ui {
    use Outcome::*;
    let mut previous = job(1, 3, Passed, 9);
    previous.boot_id = "saved".into();
    Ui::new(Snapshot {
        boot_id: "current".into(),
        workers: [1, 2]
            .map(|slot| Worker {
                slot,
                ..Worker::default()
            })
            .to_vec(),
        capacity: 2,
        auto_capacity: 3,
        runs: vec![
            job(5, 1, Unknown, 18),
            job(4, 2, Passed, 20),
            job(6, 1, Failed, 15),
            job(3, 1, Skipped, 13),
            job(2, 1, Canceled, 23),
            previous,
            job(7, 2, Passed, 16),
        ],
        ..Snapshot::default()
    })
}

fn choose(ui: &mut Ui, setting: Setting) {
    if ui.panel != Panel::Settings {
        ui.handle(Action::Settings);
    }
    ui.setting = ui.settings().iter().position(|s| *s == setting).unwrap();
}

#[test]
fn workers_stay_selected_by_identity_even_after_refresh() {
    use Action::*;
    let mut ui = model();
    ui.handle(Up);
    assert_eq!(ui.current_worker().unwrap().slot, 2);
    ui.handle(Enter);
    assert_eq!(ui.panel, Panel::Worker);
    ui.handle(Down);
    assert_eq!(ui.current_worker().unwrap().slot, 1);
    let mut next = ui.snapshot.clone();
    next.workers.reverse();
    ui.refresh(next.clone());
    assert_eq!(ui.current_worker().unwrap().slot, 1);
    ui.handle(Chart);
    ui.handle(Enter);
    assert_eq!(ui.screen, Screen::Runs);
    assert_eq!(ui.slot, Some(1));
    assert_eq!(ui.summary().total, 4);
    ui.handle(Back);
    assert_eq!(ui.summary().total, 6);
    ui.handle(Enter);
    next.workers.pop();
    ui.refresh(next);
    assert_eq!(ui.panel, Panel::None);
    assert!(!ui.notice.is_empty());
    ui.handle(Host);
    ui.handle(Enter);
    assert_eq!(ui.panel, Panel::Settings);
    ui.handle(Settings);
    assert_eq!(ui.panel, Panel::None);
    ui.handle(Back);
    assert_eq!(ui.screen, Screen::Workers);
}

#[test]
fn counts_include_unknown_jobs_and_median_rounds_up() {
    let ui = model();
    assert_eq!(
        ui.summary(),
        Summary {
            total: 6,
            passed: 2,
            failed: 1,
            canceled: 1,
            skipped: 1,
            unknown: 1,
            median: 17,
            seconds: 105,
            rate: Some(33),
        }
    );
    let edge = Run {
        duration_secs: u32::MAX,
        ..Run::default()
    };
    let stats = Summary::from_runs([&edge, &edge]);
    assert_eq!(stats.seconds, 2 * u64::from(u32::MAX));
    assert_eq!(stats.median, u32::MAX);
    assert_eq!(Ui::default().summary().rate, None);
}

#[test]
fn filters_keep_denominator_and_reach_saved_workers() {
    use Action::*;
    let mut ui = model();
    ui.handle(Runs);
    ui.handle(PageUp);
    assert_eq!(ui.selected, 0);
    ui.handle(PageDown);
    ui.handle(PageDown);
    assert_eq!(ui.selected, 5);
    ui.handle(PageUp);
    ui.handle(Up);
    assert_eq!(ui.current_run().unwrap().id, 2);
    ui.handle(Down);
    assert_eq!(ui.current_run().unwrap().id, 7);
    ui.handle(Left);
    assert_eq!(ui.outcome, Some(Outcome::Unknown));
    assert_eq!(ui.current_run().unwrap().id, 5);
    ui.handle(Right);
    ui.handle(Right);
    assert_eq!(ui.summary().total, 6);
    assert_eq!(ui.runs().len(), 2);
    ui.handle(Chart);
    assert!(ui.peak);
    ui.handle(Period);
    assert_eq!(ui.period, runfob_ui::Period::Saved);
    assert_eq!(ui.summary().total, 1);
    for expected in [Some(1), Some(2), Some(3), None] {
        ui.handle(Worker);
        assert_eq!(ui.slot, expected);
    }
    ui.handle(Period);
    assert_eq!(ui.summary().total, 7);
    ui.handle(Period);
    assert_eq!(ui.summary().total, 6);
    ui.handle(Left);
    ui.handle(Order);
    assert_eq!(ui.current_run().unwrap().duration_secs, 23);
    ui.handle(Order);
    assert_eq!(ui.current_run().unwrap().peak_memory_bytes, Some(48));
    ui.handle(Order);
    assert_eq!(ui.current_run().unwrap().id, 7);
    ui.handle(Runs);
    assert_eq!(ui.screen, Screen::Workers);
}

#[test]
fn report_limits_real_samples_to_selected_step_and_matches_its_occurrence() {
    use Action::*;
    let mut ui = model();
    ui.handle(Runs);
    ui.handle(Enter);
    assert_eq!(ui.screen, Screen::Report);
    assert_eq!(ui.previous().unwrap().id, 6);
    assert_eq!(ui.window(ui.current_run().unwrap()), Some((0, 16)));
    ui.handle(Chart);
    assert!(ui.compare);
    ui.handle(Down);
    ui.handle(Down);
    assert_eq!(ui.step, Some(1));
    assert_eq!(
        ui.trace(ui.current_run().unwrap()),
        vec![(2, Some(20.)), (3, None)]
    );
    ui.handle(Down);
    assert_eq!(ui.window(ui.previous().unwrap()), Some((4, 6)));
    let mut different = ui.previous().unwrap().clone();
    different.steps.pop();
    assert!(ui.trace(&different).is_empty());
    for (m, value) in [
        (Metric::Memory, 123_456_789.),
        (Metric::Received, 111.),
        (Metric::Sent, 333.),
    ] {
        ui.handle(Right);
        assert_eq!(ui.metric, m);
        assert_eq!(ui.trace(ui.current_run().unwrap())[0], (4, Some(value)));
    }
    ui.handle(Left);
    assert_eq!(ui.metric, Metric::Received);
    ui.handle(Up);
    assert_eq!(ui.step, Some(1));
    ui.handle(PageDown);
    ui.handle(Back);
    assert_eq!(ui.screen, Screen::Runs);
    ui.handle(Enter);
    ui.handle(Runs);
    assert_eq!(ui.screen, Screen::Workers);
    assert!(!ui.compare);
}

#[test]
fn live_refresh_retains_the_selected_step_and_matching_comparison() {
    let mut ui = model();
    for action in [Action::Runs, Action::Enter, Action::Down, Action::Chart] {
        ui.handle(action);
    }
    let mut updated = ui.snapshot.clone();
    updated.runs.push(job(8, 1, Outcome::Passed, 42));
    ui.refresh(updated);
    assert_eq!(ui.screen, Screen::Report);
    assert_eq!(ui.current_run().unwrap().id, 7);
    assert_eq!(ui.step, Some(0));
    assert!(ui.compare);
    assert_eq!(ui.previous().unwrap().id, 6);
}

#[test]
fn never_compares_unrelated_jobs_or_replaces_a_missing_report() {
    use Action::*;
    let mut ui = model();
    ui.handle(Runs);
    ui.handle(Enter);
    ui.handle(Down);
    ui.handle(Chart);
    let mut next = ui.snapshot.clone();
    let mut newer = job(8, 1, Outcome::Passed, 42);
    newer.job.git_ref = "test".into();
    next.runs.push(newer);
    next.runs.iter_mut().for_each(|r| {
        if r.id != 7 {
            r.job.workflow = "Other".into();
        }
        r.steps.clear();
    });
    ui.refresh(next.clone());
    assert_eq!(ui.current_run().unwrap().id, 7);
    assert!(ui.step.is_none() && !ui.compare);
    ui.handle(Chart);
    assert!(!ui.notice.is_empty());
    next.runs.retain(|r| r.id != 7);
    ui.refresh(next.clone());
    assert_eq!(ui.screen, Screen::Runs);
    assert!(!ui.notice.is_empty());
    next.runs.iter_mut().for_each(|r| r.job.name.clear());
    ui.refresh(next.clone());
    assert!(ui.previous().is_none());
    next.boot_id = "replacement".into();
    ui.refresh(next);
    assert_eq!(ui.screen, Screen::Workers);
}

#[test]
fn no_data_and_sparse_job_metadata_are_safe() {
    use Action::*;
    let mut ui = Ui::default();
    for action in [Down, Enter, Chart, Runs, Down, Enter, Order, Worker] {
        assert!(ui.handle(action).is_none());
    }
    assert!(ui.current_run().is_none());
    assert_eq!(ui.current_worker().map(|w| w.slot), None);
    assert_eq!(ui.screen, Screen::Runs);
    ui.handle(Back);
    ui.handle(Host);
    ui.handle(Chart);
    ui.handle(Back);
    assert_eq!(ui.panel, Panel::None);
    ui.handle(Settings);
    ui.handle(Right);
    assert_eq!(ui.snapshot.settings.workers, 0);
}

#[test]
fn settings_apply_only_after_ack_and_preserve_auto_capacity() {
    use Action::*;
    let mut ui = model();
    ui.handle(Settings);
    ui.handle(Up);
    assert_eq!(ui.settings()[ui.setting], Setting::Shutdown);
    ui.handle(Down);
    ui.handle(Chart);
    for (action, workers) in [
        (Enter, 1),
        (Right, 2),
        (Right, 3),
        (Left, 2),
        (Enter, 3),
        (Enter, 0),
    ] {
        let before = ui.snapshot.settings.clone();
        let Some(Control::Apply { settings }) = ui.handle(action) else {
            panic!("no command")
        };
        assert_eq!(settings.workers, workers);
        assert_eq!(ui.snapshot.settings, before);
        let mut next = ui.snapshot.clone();
        next.capacity = workers.max(1);
        next.settings = settings;
        ui.refresh(next);
    }
    for item in [
        Setting::Sound,
        Setting::Compact,
        Setting::Motion,
        Setting::History,
    ] {
        choose(&mut ui, item);
        assert_eq!(ui.handle(Left), None);
        let Some(Control::Apply { settings }) = ui.handle(Right) else {
            panic!("missing toggle")
        };
        ui.snapshot.settings = settings;
    }
    let s = &ui.snapshot.settings;
    assert!(s.sound && s.compact && s.reduce_motion && s.keep_history);
    let Some(Control::Apply { settings }) = ui.handle(Sound) else {
        panic!("no mute")
    };
    assert!(!settings.sound);
    choose(&mut ui, Setting::Pause);
    assert_eq!(ui.handle(Enter), Some(Control::Pause { paused: true }));
    choose(&mut ui, Setting::Retry);
    assert_eq!(ui.handle(Enter), Some(Control::Retry));
    assert_eq!(ui.handle(Left), None);
    choose(&mut ui, Setting::Host);
    ui.handle(Enter);
    assert_eq!(ui.panel, Panel::Host);
}

#[test]
fn save_requires_a_passphrase_and_cancels_on_detach() {
    use Action::*;
    let mut ui = model();
    choose(&mut ui, Setting::Save);
    ui.handle(Enter);
    assert_eq!(ui.panel, Panel::Save);
    assert!(ui.handle(Enter).is_none());
    assert!(!ui.notice.is_empty());
    ui.mask_len = 8;
    assert_eq!(ui.handle(Sound), None);
    ui.handle(Back);
    assert_eq!(ui.mask_len, 0);
    assert_eq!(ui.panel, Panel::Settings);
    ui.handle(Enter);
    ui.mask_len = 8;
    assert_eq!(ui.handle(Enter), Some(Control::Save));
    assert_eq!(ui.mask_len, 0);
    ui.handle(Enter);
    ui.mask_len = 8;
    let mut next = ui.snapshot.clone();
    next.detached = true;
    ui.refresh(next);
    assert_eq!(ui.panel, Panel::Settings);
    assert_eq!(ui.mask_len, 0);
    assert!(!ui.settings().contains(&Setting::Save));
    assert!(!ui.settings().contains(&Setting::History));
}

#[test]
fn shutdown_requires_an_explicit_choice_and_never_forces_jobs_to_end() {
    use Action::*;
    let mut ui = model();
    choose(&mut ui, Setting::Shutdown);
    ui.handle(Enter);
    assert_eq!(ui.panel, Panel::Shutdown);
    assert_eq!(ui.handle(Enter), None);
    ui.handle(Shutdown);
    ui.handle(Right);
    assert!(ui.shutdown_confirm);
    assert_eq!(ui.handle(Retry), None);
    assert_eq!(ui.handle(Back), None);
    ui.handle(Shutdown);
    assert!(!ui.shutdown_confirm);
    ui.handle(Down);
    assert_eq!(ui.handle(Enter), Some(Control::Shutdown { force: false }));
}

#[test]
fn operator_labels_are_short_and_distinct() {
    let sets = [
        model()
            .settings()
            .into_iter()
            .map(Setting::label)
            .collect::<Vec<_>>(),
        [Period::Current, Period::Saved, Period::All]
            .map(Period::label)
            .to_vec(),
        [Metric::Cpu, Metric::Memory, Metric::Received, Metric::Sent]
            .map(Metric::label)
            .to_vec(),
        [Order::Newest, Order::Duration, Order::Memory]
            .map(Order::label)
            .to_vec(),
    ];
    for group in sets {
        for (i, label) in group.iter().enumerate() {
            assert!(!label.is_empty() && label.len() < 30);
            assert!(!group[..i].contains(label));
        }
    }
}
