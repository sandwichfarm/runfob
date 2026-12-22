use super::*;
use runfob_ui::{BootMode, Setting, Worker};
use rustix::termios::{LocalModes, tcgetattr};
use std::process::Command;
use std::sync::Mutex;

fn fixture() -> Snapshot {
    Snapshot {
        boot_id: "boot".into(),
        target: "fixture/ci".into(),
        online: true,
        mode: BootMode::Safe,
        capacity: 2,
        auto_capacity: 2,
        workers: vec![Worker {
            slot: 1,
            ..Worker::default()
        }],
        ..Snapshot::default()
    }
}

fn receive_all(console: &mut Console) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while console.supervisor.polling || console.supervisor.changing {
        assert!(Instant::now() < deadline);
        console.update(Instant::now()).unwrap();
        thread::yield_now();
    }
}

#[test]
fn status_and_settings_are_serialized_and_recover_after_disconnect() {
    let supervisor = Supervisor::new(|request| match request.command {
        Control::Status => Ok(fixture()),
        Control::Apply { settings } => Ok(Snapshot {
            settings,
            ..fixture()
        }),
        _ => bail!("connection closed"),
    })
    .unwrap();
    let mut console = Console::new(supervisor);
    console.key(KeyCode::Char('s').into()).unwrap();
    console.input.ui.setting = console
        .input
        .ui
        .settings()
        .iter()
        .position(|s| *s == Setting::Save)
        .unwrap();
    console.key(KeyCode::Enter.into()).unwrap();
    assert_eq!(console.input.ui.panel, Panel::Settings);
    assert_eq!(console.input.ui.notice, DISCONNECTED);
    assert!(console.supervisor.submit(Request::status()).unwrap());
    assert!(!console.supervisor.submit(Request::status()).unwrap());
    receive_all(&mut console);
    assert!(console.connected);
    console.key(KeyCode::Char('s').into()).unwrap();
    console.key(KeyCode::Right.into()).unwrap();
    assert!(console.supervisor.changing);
    assert_eq!(console.input.ui.snapshot.settings.workers, 0);
    console.key(KeyCode::Right.into()).unwrap();
    assert!(console.input.ui.notice.contains("Waiting"));
    receive_all(&mut console);
    assert_eq!(console.input.ui.snapshot.settings.workers, 1);
    console
        .key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
        .unwrap();
    assert_eq!(console.input.ui.panel, Panel::None);
    console.key(KeyCode::Char('x').into()).unwrap();
    receive_all(&mut console);
    assert!(!console.connected);
    assert_eq!(console.input.ui.notice, DISCONNECTED);
    assert!(console.supervisor.submit(Request::status()).unwrap());
    receive_all(&mut console);
    assert!(console.input.ui.notice.is_empty());
    assert!(console.connected);
}

#[test]
fn first_snapshot_removes_the_connection_banner() {
    let supervisor = Supervisor::new(|_| Ok(fixture())).unwrap();
    let mut console = Console::new(supervisor);
    assert_eq!(console.input.ui.notice, CONNECTING);
    assert!(console.supervisor.submit(Request::status()).unwrap());
    receive_all(&mut console);
    assert!(console.input.ui.notice.is_empty());
}

#[test]
fn help_and_unknown_arguments_do_not_start_the_console() {
    assert!(run(&["-h".into()]).is_ok());
    assert!(run(&["--help".into()]).is_ok());
    assert!(run(&["--force".into()]).is_err());
}

#[path = "../tests/support/mod.rs"]
mod support;

/// Re-exec just this test with a mock supervisor. All rendering, event
/// handling and terminal setup in the child use the production console.
fn session(stage: &str) -> support::Pty {
    support::Pty::spawn(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::tty_session", "--nocapture"])
            .env("RUNFOB_TEST_CONSOLE_TTY", stage),
    )
}

#[cfg(target_os = "linux")]
fn simulated_displays(devices: &Path) {
    use framebuffer::kernel;
    use runfob_ui::Ui;
    let fb = devices.join("fb0");
    std::fs::write(&fb, []).unwrap();
    for safe in [true, false] {
        kernel::resize(640);
        let mut display = Display::open().unwrap();
        let mut ui = Ui::new(Snapshot {
            mode: BootMode::Usb,
            ..fixture()
        });
        display.draw(&ui, true, devices).unwrap();
        assert!(kernel::graphics());
        let frame = std::fs::read(&fb).unwrap();
        assert_eq!(frame.len(), 640 * 480 * 4);
        assert!(
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] != pixel[2])
        );
        if safe {
            ui.snapshot.mode = BootMode::Safe;
        } else {
            kernel::resize(800);
        }
        display.draw(&ui, true, devices).unwrap();
        assert!(!kernel::graphics());
        assert_eq!(std::fs::read(&fb).unwrap(), frame);
    }
    let inputs = devices.join("input");
    std::fs::create_dir(&inputs).unwrap();
    std::fs::write(inputs.join("event0"), b"gamepad").unwrap();
}

#[test]
fn tty_session() {
    if let Ok(stage) = std::env::var("RUNFOB_TEST_CONSOLE_TTY") {
        if stage == "restore" {
            crossterm::terminal::enable_raw_mode().unwrap();
            run(&["--restore-tty".into()]).unwrap();
        } else if stage == "offline" {
            run(&[]).unwrap();
        } else {
            let devices = tempfile::tempdir().unwrap();
            #[cfg(target_os = "linux")]
            if stage == "hardware" {
                simulated_displays(devices.path());
            }
            let state = Mutex::new(Snapshot {
                mode: if stage == "usb-fallback" {
                    BootMode::Usb
                } else {
                    BootMode::Safe
                },
                ..fixture()
            });
            let polled = AtomicBool::new(true);
            serve(devices.path(), move |req| {
                let mut snap = state.lock().unwrap();
                match req.command {
                    Control::Save => {
                        assert_eq!(req.secret.unwrap().as_str(), "fixture-passphrase");
                        snap.message = "Saved fixture".into();
                    }
                    Control::Shutdown { force: false } => snap.message = "DRAIN_ACCEPTED".into(),
                    Control::Status => {
                        if !polled.swap(false, Ordering::Relaxed) {
                            snap.target = "SECOND_POLL".into();
                        }
                    }
                    _ => bail!("Unexpected command"),
                }
                Ok(snap.clone())
            })
            .unwrap();
        }
        return;
    }
    let mut tty = session("live");
    tty.expect("fixture/ci");
    tty.expect("SECOND_POLL");
    assert!(
        !tcgetattr(&tty.slave)
            .unwrap()
            .local_modes
            .contains(LocalModes::ECHO)
    );
    tty.send(b"s");
    tty.expect("SETTINGS");
    tty.expect("Worker limit");
    tty.send(&b"\x1b[B".repeat(6));
    tty.send(b"\r");
    tty.expect("Passphrase");
    tty.send(b"fixture-passphrase\r");
    tty.expect("Saved fixture");
    assert!(!String::from_utf8_lossy(&tty.bytes).contains("fixture-passphrase"));
    tty.send(b"q");
    tty.expect("DRAIN AND POWER OFF");
    tty.send(b"\x1b[B\r");
    tty.expect("DRAIN_ACCEPTED");
    tty.stop();
    let mut recovery = session("restore");
    recovery.expect("\x1b[?1049l");
    recovery.exited();

    // A PTY cannot own tty1. A normal boot must still have full input and
    // live status when the graphics backend cannot acquire the display.
    let mut fallback = session("usb-fallback");
    fallback.expect("fixture/ci");
    #[cfg(target_os = "linux")]
    fallback.expect("using text display");
    fallback.send(b"s");
    fallback.expect("Worker limit");
    fallback.stop();

    #[cfg(target_os = "linux")]
    {
        let mut hardware = session("hardware");
        hardware.expect("graphics ready");
        hardware.expect("graphics ready");
        hardware.expect("Framebuffer mode changed");
        // The controller's Start button must open Settings with no keystrokes.
        hardware.expect("Worker limit");
        hardware.stop();
    }

    // Exercise the real startup path only when there is no supervisor to
    // contact. This test must never display or mutate live account state.
    if !Path::new(ipc::CONTROL).exists() {
        let mut offline = session("offline");
        offline.expect("unavailable");
        offline.stop();
    }
}

#[test]
fn unknown_keys_focus_and_disconnected_controllers_cannot_submit_an_unlock() {
    let supervisor = Supervisor::new(|_| Ok(fixture())).unwrap();
    let mut console = Console::new(supervisor);
    console.input.update(Some(fixture()));
    console.connected = true;
    assert!(!console.controller(false, false, vec![]).unwrap());
    assert!(
        !console
            .controller(true, false, vec![Action::Enter])
            .unwrap()
    );
    assert!(
        console
            .controller(true, true, vec![Action::Settings])
            .unwrap()
    );
    assert!(console.input.ui.gamepad);
    assert!(console.controller(false, false, vec![]).unwrap());
    assert!(!console.input.ui.gamepad);
    assert!(!console.event(Event::FocusLost).unwrap());
    assert!(console.event(Event::Resize(72, 20)).unwrap());
    assert!(console.event(Event::Key(KeyCode::F(3).into())).unwrap());
    console.input.ui.setting = console
        .input
        .ui
        .settings()
        .iter()
        .position(|v| *v == Setting::Save)
        .unwrap();
    console.key(KeyCode::Enter.into()).unwrap();
    assert!(
        console
            .controller(true, true, vec![Action::Back, Action::Enter])
            .unwrap()
    );
    assert_eq!(console.input.ui.panel, Panel::Settings);
    assert!(console.input.ui.gamepad);
    console.key(KeyCode::Enter.into()).unwrap();
    console.key(KeyCode::Char('s').into()).unwrap();
    assert_eq!(console.input.ui.mask_len, 1);
    assert!(!console.controller(true, true, vec![Action::Back]).unwrap());
    assert!(!console.controller(true, true, vec![Action::Enter]).unwrap());
    assert!(console.event(Event::FocusLost).unwrap());
    assert_eq!(console.input.ui.mask_len, 0);
    assert_eq!(console.input.ui.panel, Panel::Settings);
    assert!(!console.supervisor.changing);
}

#[test]
fn missing_audio_is_nonfatal_after_enabling_sound() {
    let supervisor = Supervisor::new(|req| {
        let Control::Apply { settings } = req.command else {
            bail!("Expected Apply")
        };
        Ok(Snapshot {
            settings,
            ..fixture()
        })
    })
    .unwrap();
    let mut console = Console::new(supervisor);
    console.sound = Sound::with_player("/not-a-real-alsa-player");
    console.input.update(Some(fixture()));
    console.connected = true;
    console.key(KeyCode::Char('m').into()).unwrap();
    receive_all(&mut console);
    let until = Instant::now() + Duration::from_secs(3);
    while !console.input.ui.notice.contains("Audio unavailable") {
        assert!(Instant::now() < until);
        console.update(Instant::now()).unwrap();
        thread::yield_now();
    }
    console.key(KeyCode::Char('s').into()).unwrap();
    assert_eq!(console.input.ui.panel, Panel::Settings);
    console.key(KeyCode::Char('m').into()).unwrap();
    receive_all(&mut console);
    assert!(!console.input.ui.snapshot.settings.sound);
}

#[test]
fn a_stopped_ipc_worker_is_detected_and_pending_requests_are_released() {
    let (send, requests) = mpsc::sync_channel(1);
    let (respond, replies) = mpsc::sync_channel(1);
    drop(requests);
    drop(respond);
    let mut disconnected = Supervisor {
        send,
        replies,
        polling: false,
        changing: false,
    };
    assert!(disconnected.submit(Request::status()).is_err());
    assert!(disconnected.receive().is_err());
    let mut broken = Console::new(disconnected);
    broken.connected = true;
    assert!(broken.event(Event::Key(KeyCode::Char('x').into())).is_err());
    assert!(broken.controller(true, true, vec![Action::Retry]).is_err());
    assert!(broken.update(Instant::now()).is_err());

    let (release, blocker) = mpsc::channel::<()>();
    let (done, stopped) = mpsc::channel::<()>();
    let active = Supervisor::new(move |_| {
        blocker.recv().unwrap();
        done.send(()).unwrap();
        Ok(fixture())
    })
    .unwrap();
    let mut console = Console::new(active);
    console.supervisor.submit(Request::status()).unwrap();
    release.send(()).unwrap();
    stopped.recv_timeout(Duration::from_secs(2)).unwrap();
    receive_all(&mut console);
    assert_eq!(console.input.ui.snapshot.target, "fixture/ci");
    console.supervisor.submit(Request::status()).unwrap();
    drop(console);
    release.send(()).unwrap();
    stopped.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(stopped.recv_timeout(Duration::from_secs(2)).is_err());
}
