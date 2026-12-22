pub(super) mod local;
use super::*;
use crate::fleet::{Action, Event, Reply, Request};
use local::script;
use runfob_core::{Credential, Job, Outcome, System, VERSION, Wifi};
use runfob_github::Registration;
use std::sync::LazyLock;

const PASSPHRASE: &str = "runfob demo only";
const ACCESS: &str = "synthetic-supervisor-credential";
const DOWNLOAD: &str = "synthetic-release-access";

fn profile() -> Profile {
    Profile {
        schema: 1,
        generation: 1,
        id: "c2a04881-a4e0-4512-b64f-81b9820a213c".into(),
        version: VERSION.into(),
        scope: Scope::Repository {
            owner: "org".into(),
            repo: "ci".into(),
        },
        credential: Credential::Token {
            token: Secret::new(ACCESS),
        },
        wifi: None,
        keyboard: "hu".into(),
        labels: vec!["Node".into(), "portable".into()],
        tools: vec!["node".into(), "python".into()],
        delivery: Delivery::Download,
        download_token: Some(Secret::new(DOWNLOAD)),
        settings: Settings {
            workers: 1,
            ..Settings::default()
        },
        history: vec![],
    }
}

fn encrypted() -> BootDisk {
    static INITIAL: LazyLock<Vec<u8>> =
        LazyLock::new(|| runfob_vault::create(&profile(), &Secret::new(PASSPHRASE)).unwrap());
    let disk = BootDisk::new(BootMode::Usb);
    std::fs::write(disk.media.path(), INITIAL.as_slice()).unwrap();
    disk
}

fn session(mode: BootMode, delivery: Delivery) -> (Session, Operations) {
    let mut profile = profile();
    if delivery == Delivery::Preload {
        profile.delivery = Delivery::Preload;
        profile.download_token = None;
    }
    Session::connect(profile, BootDisk::new(mode)).unwrap()
}

fn run_record() -> Run {
    Run {
        slot: 1,
        boot_id: "earlier".into(),
        id: 2,
        job: Job {
            repo: "org/ci".into(),
            name: "Unit tests".into(),
            ..Job::default()
        },
        outcome: Outcome::Passed,
        ..Run::default()
    }
}

fn request(command: Control, pass: Option<&str>) -> (ipc::Request, Receiver<Snapshot>) {
    let (reply, received) = mpsc::channel();
    (
        ipc::Request {
            command,
            pass: pass.map(Secret::new),
            reply,
        },
        received,
    )
}

fn send(s: &mut Session, command: Control, pass: Option<&str>) -> Snapshot {
    let (input, response) = request(command, pass);
    s.control(input).unwrap();
    response.try_recv().unwrap()
}

fn pending(s: &mut Session, now: u64) {
    let update = s.changes.recv_timeout(Duration::from_secs(60)).unwrap();
    s.update(update, now);
}

fn finish_mount(s: &mut Session, now: u64) {
    assert!(s.mounting);
    while s.mounting {
        pending(s, now);
    }
}

fn online() -> Monitor {
    Monitor {
        system: Some(System {
            address: "192.0.2.10".into(),
            gateway: "192.0.2.1".into(),
            effective_cpus: 6.0,
            memory_bytes: 16 << 30,
            available_bytes: 15 << 30,
            scratch_free_bytes: 8 << 30,
            ..System::default()
        }),
        samples: 0,
    }
}

#[test]
fn view_uses_verified_labels_and_excludes_all_secrets() {
    let release = runfob_release::fixtures::release(b"test components");
    let mut profile = profile();
    profile.history.push(run_record());
    let view = initial_view(&profile, BootMode::Safe, &release).unwrap();
    assert_eq!(
        view.labels,
        [
            "self-hosted",
            "linux",
            "x64",
            "worker",
            "node",
            "python",
            "portable"
        ]
    );
    assert_eq!(view.target, "org/ci");
    assert_eq!(view.mode, BootMode::Safe);
    assert!(view.runs.is_empty());
    let json = serde_json::to_string(&view).unwrap();
    for secret in [ACCESS, DOWNLOAD, PASSPHRASE, profile.id.as_str()] {
        assert!(!json.contains(secret));
    }
    profile.settings.keep_history = true;
    profile.scope = Scope::Organization {
        org: "team".into(),
        group_id: 42,
    };
    let other = initial_view(&profile, BootMode::Ram, &release).unwrap();
    assert_ne!(view.boot_id, other.boot_id);
    assert_eq!(other.target, "team · group 42");
    assert_eq!(other.runs[0].job.name, "Unit tests");
    profile.tools.push("unsigned".into());
    assert!(initial_view(&profile, BootMode::Usb, &release).is_err());
}

#[test]
fn encrypted_save_rejects_bad_pass_and_stale_identity_then_survives_cold_reads() {
    let disk = encrypted();
    script(|s| {
        s.answers
            .extend(["runfob wrong only", PASSPHRASE].map(Secret::new))
    });
    let opened = unlock(&disk).unwrap();
    script(|s| {
        assert_eq!(s.layouts, ["us", "de"]);
        assert_eq!(s.applied, ["hu"]);
        assert_eq!(s.delays, [Duration::from_secs(2)]);
        assert_eq!(s.events.first().unwrap(), "unlock failed");
        assert_eq!(s.events.last().unwrap(), "unlocked");
        assert!(!s.events.join(" ").contains(PASSPHRASE));
    });
    let (mut host, _) = Session::connect(opened, disk.clone()).unwrap();
    let original = host.id.clone();
    for (id, generation, pass) in [
        ("other", 1, PASSPHRASE),
        (&original, 2, PASSPHRASE),
        (&original, 1, "wrong passphrase"),
    ] {
        host.id = id.to_owned();
        host.generation = generation;
        assert!(
            send(&mut host, Control::Save, Some(pass))
                .message
                .contains("Saving")
        );
        pending(&mut host, 0);
        assert!(host.fleet.view.message.contains("Save failed"));
        assert_eq!(host.generation, generation);
        assert!(host.saving.is_none());
    }
    let settings = Settings {
        keep_history: true,
        sound: true,
        workers: 2,
        ..Settings::default()
    };
    host.fleet.view.runs.push(run_record());
    send(
        &mut host,
        Control::Apply {
            settings: settings.clone(),
        },
        None,
    );
    let response = send(&mut host, Control::Save, Some(PASSPHRASE));
    assert!(response.message.contains("Saving"));
    assert!(
        send(&mut host, Control::Save, Some(PASSPHRASE))
            .message
            .contains("Cannot save")
    );
    send(
        &mut host,
        Control::Apply {
            settings: Settings::default(),
        },
        None,
    );
    pending(&mut host, 0);
    assert!(host.fleet.view.message.contains("Newer changes"));
    assert_eq!(host.generation, 2);
    script(|s| s.answers.push_back(Secret::new(PASSPHRASE)));
    let recovered = unlock(&disk).unwrap();
    assert_eq!(recovered.settings, settings);
    assert_eq!(recovered.generation, 2);
    assert_eq!(recovered.history[0].job.name, "Unit tests");
    assert_eq!(recovered.download_token.unwrap().expose(), DOWNLOAD);
    let Credential::Token { token } = recovered.credential else {
        panic!()
    };
    assert_eq!(token.expose(), ACCESS);
    assert!(script(|s| s
        .events
        .iter()
        .any(|e| e == "saved defaults loaded")));
    send(&mut host, Control::Save, Some(PASSPHRASE));
    pending(&mut host, 0);
    assert_eq!(host.generation, 3);
    assert!(host.fleet.view.message.contains("encrypted profile"));
    let saved =
        runfob_vault::unlock(&mut disk.vault(false).unwrap(), &Secret::new(PASSPHRASE)).unwrap();
    assert!(saved.history.is_empty());
    assert_eq!(saved.settings, Settings::default());
}

#[test]
fn mount_ram_only_releases_the_drive_after_all_bundles_are_ready() {
    let (mut host, _) = session(BootMode::Ram, Delivery::Preload);
    let mut monitor = Monitor {
        system: Some(System::default()),
        ..Monitor::default()
    };
    assert!(
        send(&mut host, Control::Save, Some(PASSPHRASE))
            .message
            .contains("Cannot save")
    );
    host.poll_host(&mut monitor, 0).unwrap();
    pending(&mut host, 1);
    assert_eq!(host.fleet.view.message, "Checking worker");
    assert!(!host.fleet.view.detached);
    finish_mount(&mut host, 2);
    assert!(host.fleet.view.detached);
    assert!(host.fleet.view.message.contains("Waiting for network"));
    assert_eq!(
        script(|s| s.events.clone()),
        [
            "console ready",
            "waiting for network",
            "bundles ready",
            "safe to remove"
        ]
    );
    host.disk.present.store(false, Ordering::Release);
    host.poll_host(&mut monitor, 3).unwrap();
    assert!(!host.lost);
    assert!(
        send(&mut host, Control::Save, Some(PASSPHRASE))
            .message
            .contains("Cannot save")
    );
    assert!(!host.stopped(4));
}

#[test]
fn only_preloaded_ram_media_can_fall_back_to_usb() {
    for (mode, delivery, retry) in [
        (BootMode::Ram, Delivery::Preload, true),
        (BootMode::Ram, Delivery::Download, false),
        (BootMode::Safe, Delivery::Preload, false),
    ] {
        let (mut host, _) = session(mode, delivery);
        host.disk
            .results
            .lock()
            .unwrap()
            .push_back(Err(MountError::Memory.into()));
        host.poll_host(&mut online(), 0).unwrap();
        finish_mount(&mut host, 5);
        assert_eq!(host.mounted, retry);
        assert!(!host.fleet.view.detached);
        let attempts = host.disk.mounts.lock().unwrap().clone();
        if retry {
            assert_eq!(host.fleet.view.mode, BootMode::Usb);
            assert_eq!(attempts, [BootMode::Ram, BootMode::Usb]);
            assert!(host.fleet.view.message.contains("Keep USB attached"));
            assert!(script(|s| s
                .events
                .iter()
                .any(|e| e == "RAM short, using USB for bundles")));
        } else {
            assert_eq!(attempts, [mode]);
            assert_eq!(host.check_after, u64::MAX);
            assert_eq!(host.fleet.view.message, MountError::Memory.to_string());
        }
    }
}

#[test]
fn downloads_wait_for_network_and_respect_capped_retry_deadlines() {
    let (mut host, _) = session(BootMode::Usb, Delivery::Download);
    let mut offline = Monitor {
        system: Some(System::default()),
        ..Monitor::default()
    };
    host.poll_host(&mut offline, 0).unwrap();
    assert!(!host.mounting);
    host.poll_host(&mut Monitor::default(), 10).unwrap();
    assert!(!host.mounting);
    assert!(host.fleet.view.message.contains("measurements unavailable"));
    let mut network = online();
    let mut now = 100;
    for delay in [4000, 8000, 16000, 32000, 64000, 120000, 120000] {
        host.disk
            .results
            .lock()
            .unwrap()
            .push_back(Err(MountError::Network.into()));
        host.poll_host(&mut network, now).unwrap();
        assert!(host.mounting);
        host.poll_host(&mut network, now + 1).unwrap();
        finish_mount(&mut host, now + 2);
        now += 2 + delay;
        assert_eq!(host.check_after, now);
        assert!(host.download_token.is_some());
        host.poll_host(&mut network, now - 1).unwrap();
        assert!(!host.mounting);
    }
    host.disk
        .results
        .lock()
        .unwrap()
        .push_back(Err(anyhow::anyhow!("sensitive implementation detail")));
    host.poll_host(&mut network, now).unwrap();
    finish_mount(&mut host, now + 1);
    assert_eq!(host.check_after, u64::MAX);
    assert_eq!(host.fleet.view.message, MountError::Invalid.to_string());
    send(&mut host, Control::Retry, None);
    host.poll_host(&mut network, now + 2).unwrap();
    assert_eq!(host.connection_tries, 0);
    finish_mount(&mut host, now + 3);
    assert!(host.mounted);
    assert!(host.download_token.is_none());
    assert_eq!(host.fleet.view.message, "");
    assert_eq!(host.disk.mounts.lock().unwrap().len(), 9);
}

#[test]
fn cable_loss_does_not_get_overwritten_by_late_mount_or_save_notifications() {
    let (mut host, _) = session(BootMode::Ram, Delivery::Download);
    host.disk.present.store(false, Ordering::Release);
    let mut monitor = online();
    host.poll_host(&mut monitor, 0).unwrap();
    host.poll_host(&mut monitor, 1).unwrap();
    host.saving = Some(Settings::default());
    host.update(Update::Mounted(BootMode::Ram), 2);
    host.update(Update::WifiFailed, 3);
    host.update(Update::Saved(Some(2)), 4);
    assert!(host.lost);
    assert!(host.fleet.forced);
    assert!(!host.fleet.view.detached);
    assert!(host.download_token.is_none());
    assert_eq!(monitor.samples, 0);
    assert_eq!(script(|s| s.events.clone()), ["media lost"]);
    assert!(host.fleet.view.message.contains("removed unexpectedly"));
    assert!(host.stopped(4));
    let (mut during_io, _) = session(BootMode::Usb, Delivery::Preload);
    during_io.update(Update::MountFailed(MountError::Media), 0);
    assert!(during_io.lost);
    assert!(during_io.stopped(0));
}

#[test]
fn saved_wifi_failure_is_visible_without_blocking_ethernet() {
    let mut cfg = profile();
    cfg.wifi = Some(Wifi {
        ssid: "offline".into(),
        password: Secret::new("synthetic-wifi"),
    });
    let (mut host, _) = Session::connect(cfg, BootDisk::new(BootMode::Safe)).unwrap();
    pending(&mut host, 0);
    assert!(host.fleet.view.message.contains("saved Wi-Fi"));
    let mut network = online();
    host.poll_host(&mut network, 1000).unwrap();
    finish_mount(&mut host, 1100);
    assert!(host.mounted);
    assert!(!host.fleet.view.message.contains("synthetic"));
    host.update(Update::Mounted(BootMode::Safe), 2000);
    host.poll_host(&mut Monitor::default(), 3000).unwrap();
    assert!(host.fleet.view.message.contains("measurements unavailable"));
}

#[test]
fn controls_confirm_only_delivered_replies_and_hold_saves_during_shutdown() {
    let (mut host, _) = session(BootMode::Safe, Delivery::Download);
    let (input, response) = request(Control::Status, None);
    drop(response);
    host.control(input).unwrap();
    assert!(!host.console_ready);
    assert!(send(&mut host, Control::Pause { paused: true }, None).paused);
    assert!(send(&mut host, Control::Status, None).paused);
    assert_eq!(script(|s| s.events.clone()), ["paused", "console ready"]);
    assert!(
        send(&mut host, Control::Save, None)
            .message
            .contains("passphrase")
    );
    let settings = Settings {
        workers: 3,
        sound: true,
        ..Settings::default()
    };
    let applied = send(
        &mut host,
        Control::Apply {
            settings: settings.clone(),
        },
        None,
    );
    assert_eq!(applied.settings, settings);
    assert!(send(&mut host, Control::Shutdown { force: false }, None).stopping);
    assert!(
        send(&mut host, Control::Save, Some(PASSPHRASE))
            .message
            .contains("Cannot save")
    );
    host.saving = Some(settings);
    assert!(!host.stopped(0));
    assert!(!host.stopped(300_000));
    send(&mut host, Control::Shutdown { force: true }, None);
    assert!(!host.stopped(300_001));
    assert!(!host.stopped(320_000));
    assert!(host.stopped(320_001));
}

#[test]
fn samples_drive_real_worker_actions_and_offline_wins_over_stale_replies() {
    let (mut host, ops) = session(BootMode::Usb, Delivery::Preload);
    let mut monitor = online();
    host.updates.send(Update::Mounted(BootMode::Usb)).unwrap();
    host.advance(&mut monitor, &ops, 0, 100).unwrap();
    assert_eq!(monitor.samples, 1);
    assert!(matches!(
        ops.submitted.take().as_slice(),
        [Action::Prepare(1)]
    ));
    ops.send.send(Event::Prepared(1, true)).unwrap();
    host.advance(&mut monitor, &ops, 100, 100).unwrap();
    let actions = ops.submitted.take();
    let [Action::Api(Request::Register(1, name, labels))] = actions.as_slice() else {
        panic!()
    };
    assert!(labels.contains(&"portable".into()));
    let response = Registration {
        id: 9,
        name: name.clone(),
        config: Secret::new("one-use"),
    };
    ops.send
        .send(Event::Api(Reply::Registered(1, Ok(response))))
        .unwrap();
    host.advance(&mut monitor, &ops, 200, 100).unwrap();
    assert!(matches!(
        ops.submitted.take().as_slice(),
        [Action::Launch(1, _)]
    ));
    assert_eq!(monitor.samples, 1);
    ops.send.send(Event::Launched(1, true)).unwrap();
    host.advance(&mut monitor, &ops, 300, 100).unwrap();
    ops.send
        .send(Event::Polled(vec![1], Default::default()))
        .unwrap();
    host.advance(&mut monitor, &ops, 400, 100).unwrap();
    let remote = runfob_github::Runner {
        id: 9,
        name: name.clone(),
        online: true,
        busy: false,
    };
    ops.send
        .send(Event::Api(Reply::Inspected(1, Ok(Some(remote)))))
        .unwrap();
    monitor.system = Some(System::default());
    host.advance(&mut monitor, &ops, 1000, 101).unwrap();
    assert_eq!(monitor.samples, 2);
    assert!(!host.fleet.view.online);
    assert!(script(|s| s
        .events
        .iter()
        .any(|e| e == "waiting for network")));
}

#[test]
fn failed_operations_and_listener_loss_shutdown_instead_of_abandoning_the_fleet() {
    let (mut host, ops) = session(BootMode::Safe, Delivery::Download);
    host.update(Update::Mounted(BootMode::Safe), 0);
    assert!(host.fleet.view.message.contains("measurements unavailable"));
    host.fleet.measure(online().system.unwrap());
    host.linked = Some(true);
    host.next_sample = u64::MAX;
    host.force_deadline = Some(20);
    ops.failed.set(true);
    let (_send, commands) = mpsc::channel();
    let failed = host
        .supervise(ops, commands, &AtomicBool::new(false))
        .unwrap_err();
    assert!(format!("{failed:#}").contains("slot channel closed"));
    let (host, ops) = session(BootMode::Usb, Delivery::Download);
    let (send, commands) = mpsc::channel();
    drop(send);
    let failed = host
        .supervise(ops, commands, &AtomicBool::new(false))
        .unwrap_err();
    assert!(format!("{failed:#}").contains("Console socket closed"));
    assert_eq!(
        script(|s| s.events.iter().filter(|e| *e == "stopped").count()),
        2
    );
}

#[test]
fn boot_faults_do_not_start_the_console_or_disclose_diagnostics() {
    assert!(run().is_err());
    assert_eq!(script(|s| s.events[0].clone()), "invalid manifest");
    let drive = BootDisk::new(BootMode::Safe);
    drive.present.store(false, Ordering::Release);
    script(|s| s.answers.push_back(Secret::new(PASSPHRASE)));
    assert!(unlock(&drive).is_err());
    assert!(script(|s| s.events.iter().any(|e| e == "media lost")));
    script(|s| {
        s.disk = Some(encrypted());
        s.answers.push_back(Secret::new(PASSPHRASE));
        s.fail_broker = true;
    });
    assert!(run().is_err());
    let displayed = script(|s| s.events.join("\n"));
    assert!(displayed.contains("service failed"));
    assert!(!displayed.contains(ACCESS));
    assert!(!displayed.contains(PASSPHRASE));
    assert!(!displayed.contains("console ready"));
}

#[test]
fn full_service_start_and_signal_drain() {
    // Signal handlers are process-wide. Keep the delivery test in its own
    // process so Ctrl+C or unrelated tests cannot affect this assertion.
    const CHILD: &str = "RUNFOB_SUPERVISOR_SIGNAL_TEST";
    if std::env::var_os(CHILD).is_none() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runtime::tests::full_service_start_and_signal_drain",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("signal drain finished"));
        return;
    }
    for terminate in [false, true] {
        let (send, commands) = mpsc::channel();
        script(|s| {
            *s = local::Scenario::default();
            s.disk = Some(encrypted());
            s.answers.push_back(Secret::new(PASSPHRASE));
            s.controls = Some(commands);
            s.terminate = terminate;
        });
        let (pause, reply) = request(Control::Pause { paused: true }, None);
        send.send(pause).unwrap();
        if !terminate {
            send.send(request(Control::Shutdown { force: false }, None).0)
                .unwrap();
        }
        // If a regression fails to catch SIGTERM, a disconnected transport
        // will fail this test instead of leaving a supervisor blocked.
        drop(send);
        run().unwrap();
        assert!(reply.try_recv().unwrap().paused);
        assert_eq!(
            script(|s| s.events.clone()),
            ["unlocked", "paused", "console ready", "stopped"]
        );
    }
    println!("signal drain finished");
}

#[test]
fn saved_keyboard_applies_after_unlock_and_falls_back_to_the_working_map() {
    console_keyboard("us", "us").unwrap();
    assert!(script(|s| s.applied.is_empty()));
    console_keyboard("de", "hu").unwrap();
    script(|s| s.unavailable.push("hu".into()));
    console_keyboard("de", "hu").unwrap();
    script(|s| {
        assert_eq!(s.applied, ["hu", "hu", "de"]);
        assert!(s.events.last().unwrap().contains("DE layout"));
        s.unavailable.push("de".into());
    });
    assert!(console_keyboard("de", "hu").is_err());
}

#[test]
fn idle_ticks_keep_console_controls_responsive() {
    let (host, operations) = session(BootMode::Usb, Delivery::Download);
    let (commands, controls) = mpsc::channel();
    let client = thread::spawn(move || {
        let (status, reply) = request(Control::Status, None);
        commands.send(status).unwrap();
        reply.recv_timeout(Duration::from_secs(5)).unwrap();
        thread::sleep(SERVICE_INTERVAL * 3);
        commands
            .send(request(Control::Shutdown { force: false }, None).0)
            .unwrap();
    });
    host.supervise(operations, controls, &AtomicBool::new(false))
        .unwrap();
    client.join().unwrap();
    assert!(script(|s| s.events.iter().any(|e| e == "stopped")));
}

#[test]
fn successful_wifi_setup_leaves_connection_reporting_to_the_monitor() {
    let mut cfg = profile();
    cfg.wifi = Some(Wifi {
        ssid: "available".into(),
        password: Secret::new("synthetic-wifi"),
    });
    let (host, _) = Session::connect(cfg, BootDisk::new(BootMode::Usb)).unwrap();
    // Closing our channel lets the test wait for the worker to exit, even
    // when it succeeds without posting an error or another status change.
    drop(host.updates);
    assert!(matches!(
        host.changes.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert!(!host.fleet.view.online);
}

#[test]
fn unavailable_background_threads_fail_individually_without_stopping_jobs() {
    let (mut host, _) = session(BootMode::Usb, Delivery::Preload);
    let unavailable = || Err(std::io::Error::other("cannot allocate a thread"));
    host.saving = Some(host.fleet.view.settings.clone());
    check_task(unavailable(), &host.updates, Update::Saved(None)).unwrap();
    pending(&mut host, 0);
    assert!(host.saving.is_none());
    assert!(host.fleet.view.message.contains("Save failed"));
    host.mounting = true;
    check_task(
        unavailable(),
        &host.updates,
        Update::MountFailed(MountError::System),
    )
    .unwrap();
    pending(&mut host, 1);
    assert!(!host.mounting);
    assert_eq!(host.fleet.view.message, MountError::System.to_string());
    check_task(unavailable(), &host.updates, Update::WifiFailed).unwrap();
    pending(&mut host, 2);
    assert!(host.fleet.view.message.contains("saved Wi-Fi"));
    assert!(!host.fleet.view.stopping);
    drop(host.changes);
    assert!(check_task(unavailable(), &host.updates, Update::WifiFailed).is_err());
}
