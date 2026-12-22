use super::*;
use std::os::fd::FromRawFd;
use std::ptr;

fn pair(cols: u16, rows: u16) -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    let mut bounds = libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: two fresh fds are returned on success. No terminal name is requested.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut bounds,
        )
    };
    assert_eq!(result, 0, "{}", io::Error::last_os_error());
    // SAFETY: openpty returned two owned fds. File takes responsibility for each.
    unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
}

struct Attempt {
    passphrase: Secret,
    screen: String,
    layout: String,
    events: Vec<String>,
}

fn enter(input: &[u8], cols: u16, mut select: impl FnMut(&str) -> bool) -> Attempt {
    let (mut keyboard, tty) = pair(cols, 24);
    let mut display = keyboard.try_clone().unwrap();
    // Drain output concurrently, including when a 256-byte entry fills the PTY buffer.
    let capture = std::thread::spawn(move || {
        let mut bytes = vec![];
        let mut chunk = [0; 1024];
        while let Ok(count) = display.read(&mut chunk) {
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..count]);
        }
        String::from_utf8(bytes).unwrap()
    });
    let mut layout = "us".to_owned();
    let mut events = Vec::new();
    let passphrase = prompt_on(&tty, &mut layout, &mut select, &mut |event| {
        events.push(event.to_owned());
        if event == "unlock ready" {
            assert_eq!(termios(&tty).unwrap().c_lflag & libc::ECHO, 0);
            keyboard.write_all(input).unwrap();
        }
    })
    .unwrap();
    assert_eq!(
        termios(&tty).unwrap().c_lflag & (libc::ECHO | libc::ECHONL),
        0
    );
    drop(tty);
    let screen = capture.join().unwrap();
    Attempt {
        passphrase,
        screen,
        layout,
        events,
    }
}

#[test]
fn masked_utf8_input_and_layout_changes_on_linux_and_ansi_terminals() {
    let keys = "clear me\x15old field\x1b[[B\x1b[[A\x1bORtestá\x7fßλ⬥☀🪩\r";
    let result = enter(keys.as_bytes(), 80, |_| true);
    assert_eq!(result.passphrase.expose(), "testßλ⬥☀🪩");
    assert_eq!(result.layout, "hu");
    assert_eq!(
        result.events,
        ["unlock ready", "layout de", "layout us", "layout hu"]
    );
    assert!(result.screen.contains("Unlock your drive"));
    assert!(result.screen.contains("F1 US"));
    assert!(result.screen.contains("*********"));
    assert!(result.screen.contains("Checking your passphrase"));
    for secret in ["old field", "clear me", "test", "ß", "á", "🪩"] {
        assert!(!result.screen.contains(secret));
    }
}

#[test]
fn failed_layout_restores_the_original_and_small_screens_remain_usable() {
    let mut loads = vec![];
    let result = enter(b"temporary\x1b[12~\x1b[Anew\n", 40, |name| {
        loads.push(name.to_owned());
        name != "de"
    });
    assert_eq!(result.layout, "us");
    assert_eq!(loads, ["us", "de", "us"]);
    assert_eq!(result.events, ["unlock ready"]);
    assert!(result.screen.contains("Layout unavailable"));
    assert!(!result.screen.contains("credentials"));
    assert_eq!(result.passphrase.expose(), "new");
}

#[test]
fn over_limit_never_submits_a_truncated_secret() {
    let keys = format!("{}💬\r\x7f\x7fZ\r", "x".repeat(256));
    let attempt = enter(keys.as_bytes(), 100, |_| true);
    assert!(attempt.screen.contains("Too long"));
    assert!(attempt.screen.contains("...***"));
    assert_eq!(attempt.passphrase.expose(), format!("{}Z", "x".repeat(255)));
}

#[test]
fn rejected_inputs_and_partial_escape_sequences_stay_out_of_the_passphrase() {
    let mut keys = b"\0\x80\xff\xc2\x80\x1b[000000000000000\x1b[1;5A".to_vec();
    keys.extend(b"valid entry\r");
    assert_eq!(
        enter(&keys, 80, |_| true).passphrase.expose(),
        "valid entry"
    );
    let (mut kb, tty) = pair(80, 24);
    let _mode = Raw::enter(&tty).unwrap();
    kb.write_all(b"\x1b").unwrap();
    assert_eq!(key(&tty).unwrap(), Key::Ignore);
}

#[test]
fn failures_do_not_leave_echo_on_or_stream_fallbacks() {
    let (_kb, tty) = pair(80, 24);
    let mut layout = "us".to_owned();
    let failure = prompt_on(&tty, &mut layout, &mut |_| false, &mut |_| panic!()).unwrap_err();
    assert!(failure.to_string().contains("layout"));
    assert_eq!(termios(&tty).unwrap().c_lflag & libc::ECHO, 0);
    let file = tempfile::tempfile().unwrap();
    assert!(Raw::enter(&file).is_err());
    assert!(!load_layout("../../etc/shadow"));
}

thread_local! {
    static FILES: tempfile::TempDir = tempfile::tempdir().unwrap();
}

pub(super) fn device_path(path: &str) -> std::path::PathBuf {
    FILES.with(|files| files.path().join(path.strip_prefix("/dev/").unwrap()))
}

pub(super) fn run(tool: &str, args: &[&str], timeout: Duration) -> bool {
    assert_eq!(tool, "/usr/bin/loadkeys");
    assert_eq!(&args[..3], ["-u", "-C", TTY]);
    assert!(matches!(
        args[3],
        "/usr/share/keymaps/us.map" | "/usr/share/keymaps/de.map" | "/usr/share/keymaps/hu.map"
    ));
    assert_eq!(timeout, Duration::from_secs(5));
    true
}

#[test]
fn public_status_lines_stay_on_the_right_output_and_disallow_control_characters() {
    let tty = device_path(TTY);
    let serial = device_path(SERIAL);
    let mut layout = "us".to_owned();
    assert!(prompt(&mut layout).is_err());
    marker("missing serial port");
    message("missing display");
    File::create(&tty).unwrap();
    File::create(&serial).unwrap();
    assert!(prompt(&mut layout).is_err());
    marker("first\nsecond\x1b");
    message("retry\r\nnow");
    assert_eq!(
        std::fs::read_to_string(serial).unwrap(),
        "runfob-host: firstsecond\n"
    );
    let status = std::fs::read_to_string(tty).unwrap();
    assert!(status.contains("retrynow"));
    assert!(!status.contains("first"));
    for layout in ["us", "de", "hu"] {
        assert!(load_layout(layout));
    }
}

#[test]
fn tty_symlinks_are_never_followed() {
    let target = tempfile::NamedTempFile::new().unwrap();
    std::os::unix::fs::symlink(target.path(), device_path(TTY)).unwrap();
    message("must not be written");
    assert_eq!(target.as_file().metadata().unwrap().len(), 0);
}

#[test]
fn interrupted_unicode_and_function_keys_cannot_submit_partial_input() {
    use std::io::{Seek, SeekFrom};
    for truncated in [&b""[..], b"\xe2\x82", b"\x1b["] {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(truncated).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        assert_eq!(key(&file).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }
}

#[test]
fn a_keyboard_hangup_aborts_the_whole_attempt() {
    let (kb, tty) = pair(80, 24);
    let mut kb = Some(kb);
    let mut layout = "us".to_owned();
    let passphrase = prompt_on(&tty, &mut layout, &mut |_| true, &mut |event| {
        assert_eq!(event, "unlock ready");
        drop(kb.take());
    });
    assert!(passphrase.is_err());
}

#[test]
fn ambiguous_layout_aborts_instead_of_prompting_under_the_wrong_keymap() {
    let (mut keyboard, tty) = pair(80, 24);
    let mut calls = 0;
    let mut layout = "us".to_owned();
    let stopped = prompt_on(
        &tty,
        &mut layout,
        &mut |_| {
            calls += 1;
            calls == 1
        },
        &mut |event| {
            assert_eq!(event, "unlock ready");
            keyboard.write_all(b"\x1b[13~").unwrap();
        },
    );
    assert_eq!(calls, 3);
    assert!(stopped.unwrap_err().to_string().contains("restore"));
    assert_eq!(termios(&tty).unwrap().c_lflag & libc::ECHO, 0);
}

#[test]
fn partial_termios_changes_never_authorize_secret_entry() {
    verify_input_mode(0).unwrap();
    for mode in [
        libc::ECHO,
        libc::ECHONL,
        libc::ICANON,
        libc::ECHO | libc::ICANON,
    ] {
        assert!(verify_input_mode(mode).is_err());
    }
}
