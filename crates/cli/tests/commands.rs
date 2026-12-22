use std::process::{Command, Stdio};

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_runfob"));
    cmd.stdin(Stdio::null()).env("NO_COLOR", "1");
    cmd
}

#[test]
fn redirected_input_cannot_authorize_a_write() {
    for args in [vec![], vec!["setup"], vec!["setup", "--private-release"]] {
        let out = cli().args(args).output().unwrap();
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("runfob setup"));
        assert!(!err.contains('\x1b'));
    }
}

#[test]
fn planning_is_offline_and_accepts_flags_before_or_after_the_command() {
    let defaults = cli().arg("plan").output().unwrap();
    assert!(defaults.status.success());
    let standard = String::from_utf8(defaults.stdout).unwrap();
    assert!(standard.contains("efi, host, worker"));
    assert!(standard.contains("Toolkits      none"));

    let out = cli()
        .args([
            "--tools",
            "rust,node",
            "plan",
            "--delivery",
            "download",
            "--workers",
            "2",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("node, rust"));
    assert!(text.contains("efi, host"));
    assert!(text.contains("Worker limit  2"));
    assert!(!text.contains('\x1b'));
}

#[test]
fn helper_and_secret_flags_are_absent_from_help() {
    let out = cli().arg("--help").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("__write-device"));
    assert!(!text.contains("--token"));
    assert!(text.contains("image"));
}

#[cfg(unix)]
#[test]
fn invalid_helper_invocation_is_silent_and_does_not_parse_setup_flags() {
    // Extra arguments, closed stdin and no sudo session. The helper must
    // reject this before reading protocol bytes or discovering devices.
    let out = cli()
        .env_remove("SUDO_UID")
        .args(["__write-device", "--help"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty());
}

#[test]
fn a_local_plan_never_falls_back_to_network_on_verification_failure() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("release.json"), b"{}").unwrap();
    std::fs::write(dir.path().join("release.json.sig"), [0; 64]).unwrap();
    let out = cli()
        .args(["plan", "--release-dir"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("could not verify the local release"));
}
