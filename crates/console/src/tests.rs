use super::*;
use runfob_ui::{BootMode, Setting, Worker};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::termios::{LocalModes, tcgetattr};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::process::{Child, Command};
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

/// A genuine PTY with the production Crossterm event loop and VT renderer.
/// Re-exec only this test in the child so its input, signals and raw mode are
/// isolated from the test harness, and use an in-memory supervisor there.
struct Pty {
    child: Child,
    master: File,
    slave: File,
    bytes: Vec<u8>,
    checked: usize,
}

impl Pty {
    fn new(stage: &str) -> Self {
        let (mut master, mut slave) = (-1, -1);
        let mut size = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty receives writable fd slots and a valid initial size,
        // with no optional name buffer or termios pointer.
        let rc = unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        assert_eq!(rc, 0);
        // SAFETY: openpty succeeded and returned two distinct, owned fds.
        let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
        for file in [&master, &slave] {
            rustix::io::fcntl_setfd(file, rustix::io::FdFlags::CLOEXEC).unwrap();
        }
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::tty_session", "--nocapture"])
            .env("RUNFOB_TEST_CONSOLE_TTY", stage)
            .env("TERM", "linux")
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave.try_clone().unwrap())
            .spawn()
            .unwrap();
        Self {
            child,
            master,
            slave,
            bytes: Vec::new(),
            checked: 0,
        }
    }

    fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
    }

    fn expect(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if let Some(pos) = self.bytes[self.checked..]
                .windows(text.len())
                .position(|w| w == text.as_bytes())
            {
                self.checked += pos + text.len();
                return;
            }
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            let timeout = Timespec::try_from(Duration::from_millis(100)).unwrap();
            if poll(&mut fds, Some(&timeout)).unwrap() == 0 {
                continue;
            }
            let mut data = [0; 8192];
            let n = self.master.read(&mut data).unwrap();
            self.bytes.extend_from_slice(&data[..n]);
        }
        panic!(
            "Missing terminal text {text:?} in {:?}",
            String::from_utf8_lossy(&self.bytes[self.checked..])
        );
    }

    fn stop(&mut self) {
        // SAFETY: the target is our own live child, with an unambiguous PID.
        let rc = unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        assert_eq!(rc, 0);
        self.expect("\x1b[?1049l");
        self.exited();
    }

    fn exited(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert!(
            tcgetattr(&self.slave)
                .unwrap()
                .local_modes
                .contains(LocalModes::ECHO | LocalModes::ICANON)
        );
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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
            let state = Mutex::new(Snapshot {
                mode: if stage == "usb-fallback" {
                    BootMode::Usb
                } else {
                    BootMode::Safe
                },
                ..fixture()
            });
            let polled = AtomicBool::new(true);
            serve(move |req| {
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
    let mut tty = Pty::new("live");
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
    let mut recovery = Pty::new("restore");
    recovery.expect("\x1b[?1049l");
    recovery.exited();

    // A PTY cannot own tty1. A normal boot must still have full input and
    // live status when the graphics backend cannot acquire the display.
    let mut fallback = Pty::new("usb-fallback");
    fallback.expect("fixture/ci");
    #[cfg(target_os = "linux")]
    fallback.expect("using text display");
    fallback.send(b"s");
    fallback.expect("Worker limit");
    fallback.stop();

    // Exercise the real startup path only when there is no supervisor to
    // contact. This test must never display or mutate live account state.
    if !Path::new(ipc::CONTROL).exists() {
        let mut offline = Pty::new("offline");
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

    let (release, blocker) = mpsc::channel::<()>();
    let (done, stopped) = mpsc::channel::<()>();
    let mut active = Supervisor::new(move |_| {
        blocker.recv().unwrap();
        done.send(()).unwrap();
        Ok(fixture())
    })
    .unwrap();
    active.submit(Request::status()).unwrap();
    drop(active);
    release.send(()).unwrap();
    stopped.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(stopped.recv_timeout(Duration::from_secs(2)).is_err());
}
