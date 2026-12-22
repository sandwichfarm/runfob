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
