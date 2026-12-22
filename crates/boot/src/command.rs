use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Run a fixed system tool without inheriting the keyboard, display or logs.
/// Callers pass only public, fixed arguments. The deadline also covers a stalled D-Bus.
pub(crate) fn run(program: &str, args: &[&str], timeout: Duration) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .env_clear()
        .env("LANG", "C.UTF-8")
        .env("PATH", "/usr/bin:/usr/sbin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(ok) = wait(timeout, &mut || child.try_wait()) {
        return ok;
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

fn wait(
    timeout: Duration,
    poll: &mut dyn FnMut() -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Option<bool> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        match poll() {
            Ok(Some(status)) => return Some(status.success()),
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_timely_success_counts() {
        let second = Duration::from_secs(1);
        assert!(run("/bin/sh", &["-c", "exit 0"], second));
        assert!(!run("/bin/sh", &["-c", "exit 2"], second));
        assert!(!run("/no/such/tool", &[], second));
        assert_eq!(
            wait(second, &mut || Err(std::io::Error::other("no child"))),
            None
        );
        assert!(!run("/bin/sh", &["-c", "exec sleep 2"], Duration::ZERO));
    }
}
