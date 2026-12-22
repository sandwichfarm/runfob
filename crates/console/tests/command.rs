#![cfg(unix)]
use std::process::{Command, Stdio};

#[test]
fn never_attempts_interactive_use_with_redirected_stdio() {
    for args in [vec![], vec!["--restore-tty"], vec!["--unknown"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_runfob-console"))
            .args(&args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
    let help = Command::new(env!("CARGO_BIN_EXE_runfob-console"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--restore-tty"));
}

mod support;

#[test]
fn executable_restores_an_attached_pty_without_a_running_supervisor() {
    let mut tty = support::Pty::spawn(
        Command::new(env!("CARGO_BIN_EXE_runfob-console")).arg("--restore-tty"),
    );
    tty.expect("\x1b[?1049l");
    tty.exited();
}

#[test]
fn disconnected_binary_restores_the_terminal_after_sigterm() {
    // Never connect a test binary to a real appliance's service.
    if std::path::Path::new("/run/runfob/control.sock").exists() {
        return;
    }
    let mut tty = support::Pty::spawn(&mut Command::new(env!("CARGO_BIN_EXE_runfob-console")));
    tty.expect("unavailable");
    tty.send(b"s");
    tty.expect("Worker limit");
    tty.stop();
}
