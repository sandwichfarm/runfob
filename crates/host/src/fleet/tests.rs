use super::*;
use runfob_core::{Job, MAX_SAMPLES, Outcome, Run, Settings, Step};
use std::time::Duration;

fn host() -> System {
    System {
        effective_cpus: 6.0,
        memory_bytes: 16 << 30,
        available_bytes: 15 << 30,
        scratch_free_bytes: 8 << 30,
        address: "192.0.2.18".into(),
        gateway: "192.0.2.1".into(),
        ..System::default()
    }
}

fn fleet() -> Fleet {
    let mut f = Fleet::new(Snapshot {
        settings: Settings {
            workers: 1,
            ..Settings::default()
        },
        labels: vec!["runfob".into()],
        boot_id: "boot".into(),
        ..Snapshot::default()
    });
    f.mounted();
    f.measure(host());
    f
}

fn start(f: &mut Fleet) -> String {
    assert!(matches!(f.tick(0).as_slice(), [Action::Prepare(1)]));
    assert!(f.tick(1).is_empty());
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Preparing);
    f.event(Event::Prepared(1, true), 100, 1);
    let actions = f.tick(110);
    let [Action::Api(Request::Register(1, name, labels))] = actions.as_slice() else {
        panic!("{actions:?}")
    };
    assert_eq!(labels, &["runfob"]);
    assert!(f.tick(300).is_empty());
    name.clone()
}

fn register(f: &mut Fleet, name: &str) -> Option<Action> {
    f.event(
        Event::Api(Reply::Registered(
            1,
            Ok(Registration {
                name: name.into(),
                id: 9,
                config: Secret::new("one-use"),
            }),
        )),
        200,
        1,
    )
}

fn remote(f: &Fleet) -> Runner {
    Runner {
        id: 9,
        name: f.slots[&1].worker.runner_name.clone(),
        online: true,
        busy: false,
    }
}

fn active() -> Fleet {
    let mut f = fleet();
    let name = start(&mut f);
    let launch = register(&mut f, &name).unwrap();
    assert!(matches!(launch, Action::Launch(1, _)));
    assert!(!format!("{launch:?}").contains("one-use"));
    f.event(Event::Launched(1, true), 250, 2);
    assert!(matches!(f.tick(300).as_slice(), [Action::Poll(_)]));
    let idle = Reading {
        state: Phase::Listening,
        cpu_usec: Some(100),
        ..Reading::default()
    };
    polled(&mut f, 300, idle);
    assert!(matches!(
        f.tick(500).as_slice(),
        [Action::Api(Request::Inspect(1, 9))]
    ));
    let r = remote(&f);
    f.event(Event::Api(Reply::Inspected(1, Ok(Some(r)))), 600, 3);
    assert!(f.view.online);
    f
}

fn busy() -> Reading {
    Reading {
        state: Phase::Busy,
        job: Some(Job {
            repo: "org/build".into(),
            name: "Tests\u{202e}".into(),
            run_id: 42,
            ..Job::default()
        }),
        cpu_usec: Some(1_000_100),
        memory_bytes: Some(1 << 30),
        rx_bytes: Some(100),
        tx_bytes: Some(20),
        scratch_bytes: Some(42),
    }
}

fn polled(f: &mut Fleet, now: u64, r: Reading) {
    f.event(
        Event::Polled(vec![1], BTreeMap::from([(1, r)])),
        now,
        now / 1000 + 1000,
    );
}
fn cleanup(f: &mut Fleet, now: u64, ok: bool) {
    assert!(matches!(f.tick(now).as_slice(), [Action::Cleanup(1)]));
    f.event(Event::Cleaned(1, ok), now + 2, 1);
}
fn pause(f: &mut Fleet) {
    f.control(Control::Pause { paused: true });
}

#[test]
fn observed_job_keeps_history_and_retires_before_reuse() {
    let mut f = active();
    assert!(matches!(f.tick(2300).as_slice(), [Action::Poll(_)]));
    polled(&mut f, 2300, busy());
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Running);
    let mut second = busy();
    second.cpu_usec = Some(4_000_100);
    second.rx_bytes = Some(2150);
    second.tx_bytes = Some(220);
    second.memory_bytes = Some(2 << 30);
    polled(&mut f, 4300, second);
    pause(&mut f);
    polled(
        &mut f,
        6300,
        Reading {
            state: Phase::Busy,
            ..Reading::default()
        },
    );
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Draining);
    polled(
        &mut f,
        8300,
        Reading {
            state: Phase::Finished,
            ..Reading::default()
        },
    );
    cleanup(&mut f, 8500, true);
    let run = &f.view.runs[0];
    run.validate().unwrap();
    assert_eq!(run.job.name, "Tests");
    assert_eq!((run.duration_secs, run.outcome), (6, Outcome::Unknown));
    assert_eq!(run.peak_memory_bytes, Some(2 << 30));
    assert_eq!(run.avg_cpu_pct, Some(75.0));
    assert_eq!(run.rx_bytes, Some(2050));
    assert_eq!(run.tx_bytes, Some(200));
    assert_eq!(run.samples[1].rx_bps, Some(1025));
    assert_eq!(run.samples[2].cpu_pct, None);
    assert_eq!(run.started, 1002);
    assert_eq!(
        f.notices,
        ["slot 1 listening", "slot 1 busy", "slot 1 cleaned"]
    );
    assert!(matches!(
        f.tick(9000).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
    f.event(Event::Api(Reply::Retired(1, Ok(()))), 9500, 0);
    assert!(matches!(
        f.tick(9600).as_slice(),
        [Action::Api(Request::Report(9, _, _))]
    ));
    assert!(f.empty());
    f.event(Event::Api(Reply::Report(9, Ok(None))), 9700, 1);
    assert!(f.tick(10600).is_empty());
    assert!(matches!(
        f.tick(15000).as_slice(),
        [Action::Api(Request::Report(9, _, _))]
    ));
    let result = JobReport {
        job: Job {
            job_id: 123,
            ..f.view.runs[0].job.clone()
        },
        completed: true,
        outcome: Outcome::Passed,
        steps: vec![Step {
            name: "Test\n".into(),
            ..Step::default()
        }],
    };
    f.event(Event::Api(Reply::Report(9, Ok(Some(result)))), 16000, 1);
    assert_eq!(f.view.runs[0].steps[0].name, "Test");
    assert_eq!(f.view.runs[0].outcome, Outcome::Passed);
    f.control(Control::Pause { paused: false });
    assert!(matches!(f.tick(17000).as_slice(), [Action::Prepare(1)]));
    assert!(f.slots[&1].worker.runner_name.ends_with("-2"));
}

#[test]
fn long_run_downsamples_without_losing_totals() {
    let mut recorder = Recorder::default();
    let mut worker = Worker {
        slot: 1,
        ..Worker::default()
    };
    assert!(recorder.clone().finish("old").is_none());
    for i in 0..9000 {
        let r = Reading {
            cpu_usec: Some(i * 3_000_000),
            tx_bytes: Some(i * 200),
            memory_bytes: Some(if i == 15 { 900 } else { 1 }),
            ..busy()
        };
        recorder.record(&mut worker, r, i * 2000, 0);
    }
    let run = recorder.finish("boot").unwrap();
    run.validate().unwrap();
    assert_eq!(run.peak_memory_bytes, Some(900));
    assert!(run.samples.len() <= MAX_SAMPLES);
    assert_eq!(run.samples[0].elapsed_secs, 0);
    assert_eq!(run.avg_cpu_pct, Some(75.0));
    assert_eq!(run.tx_bytes, Some(8999 * 200));
}

#[test]
fn resource_ceiling_pause_and_pressure_hold_registrations() {
    let mut f = fleet();
    assert_eq!(f.view.auto_capacity, 2);
    assert_eq!(f.view.capacity, 1);
    f.control(Control::Apply {
        settings: Settings::default(),
    });
    assert_eq!(f.view.capacity, 2);
    f.control(Control::Apply {
        settings: Settings {
            workers: 20,
            ..Settings::default()
        },
    });
    assert_eq!(f.view.capacity, 2);
    f.control(Control::Status);
    f.control(Control::Save);
    f.disconnected();
    assert!(f.tick(0).is_empty());
    f.measure(System {
        memory_pressure: true,
        ..host()
    });
    assert!(f.tick(0).is_empty());
    f.measure(host());
    assert!(matches!(f.tick(0).as_slice(), [Action::Prepare(1)]));
    f.event(Event::Prepared(1, true), 5, 0);
    pause(&mut f);
    cleanup(&mut f, 100, true);
    assert!(f.tick(101).is_empty());
    f.control(Control::Retry);
    assert!(f.retry);
    f.control(Control::Shutdown { force: false });
    f.control(Control::Pause { paused: false });
    assert!(f.view.stopping && f.view.paused);
}

#[test]
fn network_failures_block_duplicate_jit_and_honor_cooldown() {
    let mut f = fleet();
    start(&mut f);
    f.event(
        Event::Api(Reply::Registered(
            1,
            Err(Error::RateLimited(Duration::from_secs(60))),
        )),
        300,
        0,
    );
    cleanup(&mut f, 400, true);
    f.control(Control::Retry);
    f.measure(host());
    assert!(f.tick(60_000).is_empty());
    assert!(matches!(f.tick(60_300).as_slice(), [Action::Prepare(1)]));
    let mut f = fleet();
    start(&mut f);
    f.event(
        Event::Api(Reply::Registered(1, Err(Error::Forbidden))),
        300,
        0,
    );
    cleanup(&mut f, 400, true);
    assert!(f.tick(600_000).is_empty());
    assert!(f.blocked);
    f.control(Control::Retry);
    f.measure(host());
    assert!(matches!(f.tick(600_100).as_slice(), [Action::Prepare(1)]));
}

#[test]
fn timeout_reconciles_identity_and_never_repeats_a_post() {
    for found in [false, true] {
        let mut f = fleet();
        let name = start(&mut f);
        f.event(
            Event::Api(Reply::Registered(1, Err(Error::Uncertain))),
            300,
            0,
        );
        cleanup(&mut f, 400, true);
        assert!(matches!(f.tick(410).as_slice(),[Action::Api(Request::Find(1,n))] if n==&name));
        let remote = found.then_some(Runner {
            id: 9,
            name,
            online: false,
            busy: false,
        });
        f.event(Event::Api(Reply::Found(1, Ok(remote))), 420, 0);
        if found {
            assert!(matches!(
                f.tick(440).as_slice(),
                [Action::Api(Request::Retire(1, 9, _))]
            ));
            f.event(Event::Api(Reply::Retired(1, Ok(()))), 460, 0);
        } else {
            assert!(f.tick(15_000).is_empty());
            assert!(matches!(
                f.tick(16_000).as_slice(),
                [Action::Api(Request::Find(1, _))]
            ));
            f.event(Event::Api(Reply::Found(1, Ok(None))), 16_100, 0);
        }
        assert!(matches!(f.tick(22000).as_slice(), [Action::Prepare(1)]));
    }
}

#[test]
fn quarantine_and_retry_after_failed_cleanup() {
    let mut f = fleet();
    f.tick(0);
    f.event(Event::Prepared(1, false), 100, 0);
    cleanup(&mut f, 120, false);
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Blocked);
    assert!(f.tick(100_000).is_empty());
    f.control(Control::Retry);
    cleanup(&mut f, 100_100, true);
    assert!(matches!(f.tick(101_000).as_slice(), [Action::Prepare(1)]));
}

#[test]
fn no_launch_if_the_operator_pauses_during_create() {
    let mut f = fleet();
    let name = start(&mut f);
    pause(&mut f);
    assert!(register(&mut f, &name).is_none());
    cleanup(&mut f, 1000, true);
    assert!(matches!(
        f.tick(1100).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
}

#[test]
fn pause_rechecks_busy_worker_and_waits_for_exit() {
    let mut f = active();
    polled(
        &mut f,
        1550,
        Reading {
            state: Phase::Listening,
            ..Reading::default()
        },
    );
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Idle);
    pause(&mut f);
    polled(&mut f, 1700, Reading::default());
    assert!(matches!(
        f.tick(1700).as_slice(),
        [Action::Api(Request::Retire(_, _, _))]
    ));
    f.event(Event::Api(Reply::Retired(1, Err(Error::Busy))), 1800, 0);
    polled(&mut f, 1900, busy());
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Draining);
    f.control(Control::Shutdown { force: true });
    cleanup(&mut f, 2200, true);
    assert!(f.tick(2800).is_empty());
    assert!(f.empty());
}

#[test]
fn cap_history_by_records_and_ignore_stale_replies() {
    let mut f = active();
    f.view.runs = vec![Run::default(); MAX_RUNS];
    polled(
        &mut f,
        900,
        Reading {
            state: Phase::Finished,
            ..busy()
        },
    );
    cleanup(&mut f, 950, true);
    polled(&mut f, 1200, busy());
    assert_eq!(f.view.runs.len(), MAX_RUNS);
    assert_eq!(f.view.runs[0].id, 9);
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Cleaning);
}

#[test]
fn memory_falling_during_preparation_or_registration_prevents_launch() {
    let scarce = System {
        available_bytes: 3 << 30,
        ..host()
    };
    let mut f = fleet();
    f.tick(0);
    f.measure(scarce.clone());
    f.event(Event::Prepared(1, true), 1, 0);
    cleanup(&mut f, 2, true);
    assert!(f.tick(10_000).is_empty());
    assert!(f.empty());

    let mut f = fleet();
    let name = start(&mut f);
    f.measure(scarce);
    assert!(register(&mut f, &name).is_none());
    cleanup(&mut f, 210, true);
    assert!(matches!(
        f.tick(220).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
}

#[test]
fn never_block_worker_statistics_on_slow_inspections_or_resurrect_a_finished_listener() {
    let mut f = active();
    let before = remote(&f);
    f.slots.get_mut(&1).unwrap().api_due = 0;
    assert!(matches!(
        f.tick(700).as_slice(),
        [Action::Api(Request::Inspect(1, 9))]
    ));
    assert!(matches!(f.tick(2300).as_slice(), [Action::Poll(_)]));
    polled(&mut f, 2400, busy());
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Running);
    polled(
        &mut f,
        4300,
        Reading {
            state: Phase::Finished,
            ..busy()
        },
    );
    cleanup(&mut f, 4400, true);
    f.event(Event::Api(Reply::Inspected(1, Ok(Some(before)))), 4700, 0);
    assert!(matches!(
        f.tick(4750).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
}

#[test]
fn retiring_idle_workers_backs_off_even_with_fresh_local_polls() {
    let mut f = active();
    pause(&mut f);
    assert!(matches!(
        f.tick(800).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
    f.event(Event::Api(Reply::Retired(1, Err(Error::Network))), 900, 0);
    let idle = Reading {
        state: Phase::Listening,
        ..Reading::default()
    };
    for time in (3000..30_000).step_by(2000) {
        assert!(matches!(f.tick(time).as_slice(), [Action::Poll(_)]));
        polled(&mut f, time + 50, idle.clone());
        assert!(f.tick(time + 200).is_empty());
    }
    polled(&mut f, 30_800, idle);
    assert!(matches!(
        f.tick(30_900).as_slice(),
        [Action::Api(Request::Retire(1, 9, _))]
    ));
    f.event(Event::Api(Reply::Retired(1, Ok(()))), 31_000, 0);
    cleanup(&mut f, 31_100, true);
    f.tick(31_200);
    assert!(f.empty());
}

#[test]
fn a_paused_registration_is_reconciled_after_release_or_quarantine() {
    for reason in [Error::Network, Error::Forbidden] {
        let permanent = reason.permanent();
        let mut f = fleet();
        let name = start(&mut f);
        pause(&mut f);
        register(&mut f, &name);
        cleanup(&mut f, 210, true);
        f.tick(300);
        f.event(Event::Api(Reply::Retired(1, Err(reason))), 400, 0);
        if permanent {
            assert!(f.tick(60_000).is_empty());
            f.control(Control::Retry);
        } else {
            assert!(f.tick(30_000).is_empty());
        }
        assert!(matches!(
            f.tick(61_000).as_slice(),
            [Action::Api(Request::Retire(1, 9, _))]
        ));
    }
}

#[test]
fn a_disconnected_operator_can_retry_or_abandon_unknown_registrations() {
    for found in [
        Err(Error::Forbidden),
        Err(Error::Network),
        Ok(Some(remote(&active()))),
    ] {
        let mut f = fleet();
        start(&mut f);
        f.event(
            Event::Api(Reply::Registered(1, Err(Error::Uncertain))),
            300,
            0,
        );
        cleanup(&mut f, 400, true);
        f.tick(500);
        f.event(Event::Api(Reply::Found(1, found)), 600, 0);
        assert!(f.tick(1000).is_empty());
        if f.slots[&1].stage == Stage::Quarantined {
            f.control(Control::Retry);
        }
        assert!(matches!(
            f.tick(31_000).as_slice(),
            [Action::Api(Request::Find(..))]
        ));
        f.event(
            Event::Api(Reply::Found(1, Err(Error::Forbidden))),
            31_010,
            0,
        );
        f.control(Control::Shutdown { force: true });
        f.tick(31_020);
        f.tick(31_030);
        assert!(f.empty());
    }
}

#[test]
fn failed_launch_failed_polling_and_listeners_that_never_reach_github() {
    let mut f = fleet();
    let name = start(&mut f);
    register(&mut f, &name);
    f.event(Event::Launched(1, false), 300, 0);
    cleanup(&mut f, 400, true);
    assert!(f.view.message.contains("listener"));
    let mut f = active();
    for at in [2500, 4600, 6900] {
        f.event(Event::Polled(vec![1], BTreeMap::new()), at, 0);
    }
    assert_eq!(f.snapshot().workers[0].state, WorkerState::Blocked);
    polled(
        &mut f,
        9000,
        Reading {
            state: Phase::Failed,
            ..Reading::default()
        },
    );
    cleanup(&mut f, 9100, true);
    assert!(f.view.runs.is_empty());
    let mut f = active();
    f.event(
        Event::Api(Reply::Inspected(1, Err(Error::Network))),
        11_000,
        0,
    );
    polled(&mut f, 181_000, Reading::default());
    cleanup(&mut f, 181_100, true);
    assert!(f.view.message.contains("did not connect"));
}

#[test]
fn expired_or_inconsistent_remote_identity_stops_the_correct_slot() {
    for response in [
        None,
        Some(Runner {
            id: 8,
            ..remote(&active())
        }),
    ] {
        let mut f = active();
        let mismatched = response.is_some();
        f.event(Event::Api(Reply::Inspected(1, Ok(response))), 122_000, 0);
        cleanup(&mut f, 123_000, true);
        assert_eq!(f.blocked, mismatched);
    }
}

fn awaiting_report(id: u64, due: u64) -> PendingReport {
    PendingReport {
        id,
        name: format!("worker-{id}"),
        count: 0,
        due,
    }
}

#[test]
fn earlier_retries_do_not_delay_a_fresh_report_or_modify_another_boot() {
    let mut f = fleet();
    pause(&mut f);
    f.view.runs = (1..=3)
        .map(|id| Run {
            id,
            boot_id: f.view.boot_id.clone(),
            ..Run::default()
        })
        .collect();
    f.queue_report(awaiting_report(1, 10_000));
    f.queue_report(awaiting_report(404, 5));
    f.queue_report(awaiting_report(2, 6));
    assert!(matches!(
        f.tick(10).as_slice(),
        [Action::Api(Request::Report(2, _, _))]
    ));
    f.event(
        Event::Api(Reply::Report(
            2,
            Err(Error::RateLimited(Duration::from_secs(3))),
        )),
        11,
        0,
    );
    f.queue_report(awaiting_report(3, 12));
    assert!(f.tick(3010).is_empty());
    assert!(matches!(
        f.tick(3011).as_slice(),
        [Action::Api(Request::Report(3, _, _))]
    ));
    let report = JobReport {
        job: Job::default(),
        outcome: Outcome::Passed,
        completed: false,
        steps: vec![],
    };
    f.event(Event::Api(Reply::Report(3, Ok(Some(report)))), 3100, 0);
    assert_eq!(f.view.runs[2].outcome, Outcome::Unknown);
    assert!(matches!(
        f.tick(5011).as_slice(),
        [Action::Api(Request::Report(2, _, _))]
    ));
    f.event(Event::Api(Reply::Report(2, Err(Error::Forbidden))), 5012, 0);
    f.view.runs[2].boot_id = "previous".into();
    assert!(f.tick(9000).is_empty());
    assert!(matches!(
        f.tick(10000).as_slice(),
        [Action::Api(Request::Report(1, _, _))]
    ));
}

#[test]
fn reserved_slots_compete_for_real_resources() {
    let mut f = fleet();
    f.control(Control::Apply {
        settings: Settings::default(),
    });
    f.tick(0);
    assert!(f.tick(2000).is_empty());
    f.event(Event::Prepared(1, true), 2100, 0);
    assert!(matches!(
        f.tick(2200).as_slice(),
        [Action::Api(Request::Register(..))]
    ));
    assert!(f.tick(2300).is_empty());
    f.control(Control::Retry);
    let mut f = fleet();
    f.control(Control::Retry);
    assert!(f.initial_limit.is_none());
    f.measure(host());
    assert!(f.initial_limit.is_some());
}

#[test]
fn second_slot_reserves_its_share_and_inspection_events_only_announce_changes() {
    let mut f = active();
    f.control(Control::Apply {
        settings: Settings::default(),
    });
    let r = remote(&f);
    f.event(Event::Api(Reply::Inspected(1, Ok(Some(r)))), 1000, 0);
    assert_eq!(f.notices.len(), 1);
    assert!(matches!(f.tick(2050).as_slice(), [Action::Prepare(2)]));
    f.event(Event::Prepared(2, true), 2100, 0);
    f.measure(System {
        available_bytes: 8 << 30,
        ..host()
    });
    assert!(matches!(f.tick(2110).as_slice(), [Action::Cleanup(2)]));
    f.event(Event::Cleaned(2, true), 2200, 0);
    assert!(matches!(f.tick(2300).as_slice(), [Action::Poll(_)]));
    polled(
        &mut f,
        2350,
        Reading {
            state: Phase::Busy,
            ..Reading::default()
        },
    );
    f.event(Event::Api(Reply::Inspected(1, Ok(None))), 2400, 0);
    assert_eq!(f.slots[&1].stage, Stage::Watching);
    polled(
        &mut f,
        4000,
        Reading {
            state: Phase::Finished,
            ..Reading::default()
        },
    );
    pause(&mut f);
    cleanup(&mut f, 4100, true);
    assert_eq!(f.view.runs.len(), 1);
    assert!(f.reports.is_empty());
}

#[test]
fn a_report_arriving_after_eviction_cannot_modify_an_unrelated_run() {
    let mut f = fleet();
    pause(&mut f);
    f.view.runs.push(Run {
        id: 8,
        boot_id: f.view.boot_id.clone(),
        ..Run::default()
    });
    f.queue_report(awaiting_report(8, 0));
    assert!(matches!(
        f.tick(2).as_slice(),
        [Action::Api(Request::Report(8, _, _))]
    ));
    f.view.runs[0].boot_id = "earlier".to_string();
    let report = JobReport {
        job: Job::default(),
        outcome: Outcome::Passed,
        completed: true,
        steps: vec![],
    };
    f.event(Event::Api(Reply::Report(8, Ok(Some(report)))), 100, 0);
    assert_eq!(f.view.runs[0].outcome, Outcome::Unknown);
    assert!(f.reports.is_empty());
}
