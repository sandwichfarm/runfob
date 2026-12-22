//! The interactive CLI remains unprivileged. sudo authenticates on /dev/tty,
//! leaving the two anonymous pipes exclusively for the writer protocol.
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, Permissions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::{Builder, TempDir};

pub(crate) fn launch(
    exe: &Path,
    transfer: impl FnOnce(&mut dyn Write, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    // SAFETY: geteuid has no preconditions or failure case.
    let uid = unsafe { libc::geteuid() };
    run(&mut writer_command(uid, exe)?, transfer)
}

fn writer_command(uid: libc::uid_t, exe: &Path) -> Result<Command> {
    ensure!(uid != 0, "run setup as your regular user");
    ensure!(
        exe.is_absolute() && exe.is_file() && exe == std::env::current_exe()?.canonicalize()?,
        "invalid writer executable"
    );
    // On Linux the kernel's reference to our running image survives a rename
    // or replacement of the user's installation during the password prompt.
    #[cfg(target_os = "linux")]
    let exe = PathBuf::from(format!("/proc/{}/exe", std::process::id()));
    let mut command = Command::new("/usr/bin/sudo");
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .args(["-k", "-p", "runfob USB writer · password for %p › ", "--"])
        .arg(exe)
        .arg("__write-device");
    Ok(command)
}

fn run(
    command: &mut Command,
    transfer: impl FnOnce(&mut dyn Write, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("could not launch the USB writer with sudo")?;
    let result = {
        let mut input = child.stdin.take().context("missing USB writer input")?;
        let mut output = child.stdout.take().context("missing USB writer output")?;
        transfer(&mut input, &mut output)
    };
    // Closing both pipes first lets an aborted helper finish without waiting
    // forever for the rest of a request or blocking on pending progress.
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "USB writer failed or was interrupted");
    Ok(())
}

pub(crate) fn serve(handler: fn(&mut dyn Read, &mut dyn Write) -> Result<()>) -> Result<()> {
    Session {
        // SAFETY: geteuid has no preconditions or failure case.
        effective_uid: unsafe { libc::geteuid() },
        arguments: std::env::args_os().skip(1).take(2).collect(),
        calling_uid: std::env::var("SUDO_UID").ok(),
    }
    .handle(handler)
}

struct Session {
    effective_uid: libc::uid_t,
    arguments: Vec<std::ffi::OsString>,
    calling_uid: Option<String>,
}

impl Session {
    fn handle(self, handler: fn(&mut dyn Read, &mut dyn Write) -> Result<()>) -> Result<()> {
        authenticate(
            self.effective_uid,
            self.arguments.into_iter(),
            self.calling_uid.as_deref(),
            libc::STDIN_FILENO,
            libc::STDOUT_FILENO,
        )?;
        // Setup owns Ctrl+C once the user confirms. If it exits instead, a
        // failed pipe operation stops the helper and drops the staging guard.
        ignore_signal(libc::SIGINT)?;
        handler(&mut io::stdin().lock(), &mut io::stdout().lock())
    }
}

fn ignore_signal(signal: libc::c_int) -> Result<()> {
    // SAFETY: called only by the dedicated writer before native threads start.
    ensure!(
        unsafe { libc::signal(signal, libc::SIG_IGN) } != libc::SIG_ERR,
        "could not protect the USB writer from interruption"
    );
    Ok(())
}

fn authenticate(
    effective_uid: libc::uid_t,
    arguments: impl Iterator<Item = std::ffi::OsString>,
    calling_uid: Option<&str>,
    input: libc::c_int,
    output: libc::c_int,
) -> Result<()> {
    ensure!(
        effective_uid == 0
            && arguments.eq([std::ffi::OsStr::new("__write-device")])
            && calling_uid.is_some_and(|uid| uid.parse::<u32>().is_ok_and(|n| n > 0))
            && pipe(input)
            && pipe(output),
        "USB writer requires an authenticated setup session"
    );
    Ok(())
}

fn pipe(fd: libc::c_int) -> bool {
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: fstat initializes the entire stat structure on success.
    unsafe {
        libc::fstat(fd, info.as_mut_ptr()) == 0
            && info.assume_init().st_mode & libc::S_IFMT == libc::S_IFIFO
    }
}

pub(crate) fn staging_parent() -> Result<PathBuf> {
    // Do not honor TMPDIR or any path provided by the initiating process.
    let root = Path::new("/var/tmp").canonicalize()?;
    validate_parent(&fs::metadata(&root)?)?;
    Ok(root)
}

fn validate_parent(meta: &fs::Metadata) -> Result<()> {
    ensure!(
        meta.is_dir() && meta.uid() == 0 && (meta.mode() & 0o022 == 0 || meta.mode() & 0o1000 != 0),
        "unsafe system temporary directory"
    );
    Ok(())
}

pub(crate) fn staging_root() -> Result<TempDir> {
    Ok(Builder::new()
        .prefix("runfob-")
        .permissions(Permissions::from_mode(0o700))
        .tempdir_in(staging_parent()?)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, os::fd::AsRawFd};

    fn echo(request: &mut dyn Write, response: &mut dyn Read) -> Result<()> {
        request.write_all(b"roundtrip")?;
        let mut answer = [0; 9];
        response.read_exact(&mut answer)?;
        assert_eq!(answer, *b"roundtrip");
        Ok(())
    }

    #[test]
    fn writer_is_private_and_uses_only_the_running_executable() {
        let path = std::env::current_exe().unwrap().canonicalize().unwrap();
        let command = writer_command(501, &path).unwrap();
        assert_eq!(command.get_program(), OsStr::new("/usr/bin/sudo"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args.len(), 6);
        assert_eq!(args[0], "-k");
        assert_eq!(args[3], "--");
        assert_eq!(args[5], "__write-device");
        #[cfg(target_os = "linux")]
        assert_eq!(
            args[4],
            OsStr::new(&format!("/proc/{}/exe", std::process::id()))
        );
        #[cfg(target_os = "macos")]
        assert_eq!(args[4], path);
        assert_eq!(command.get_envs().count(), 1);
        assert!(writer_command(0, &path).is_err());
        assert!(writer_command(501, Path::new("/bin/cat")).is_err());
        assert!(writer_command(501, Path::new("runfob")).is_err());
        assert!((crate::SYSTEM.launch)(Path::new("runfob"), &mut echo).is_err());
        assert!(crate::helper().is_err());
    }

    #[test]
    fn helper_requires_exact_arguments_and_admin_and_two_pipes() {
        let (reader, writer) = io::pipe().unwrap();
        let input = reader.as_raw_fd();
        let output = writer.as_raw_fd();
        let args = || [std::ffi::OsString::from("__write-device")].into_iter();
        authenticate(0, args(), Some("501"), input, output).unwrap();
        for invalid in [None, Some("root"), Some("0"), Some("-1")] {
            assert!(authenticate(0, args(), invalid, input, output).is_err());
        }
        assert!(authenticate(501, args(), Some("501"), input, output).is_err());
        assert!(authenticate(0, args().chain(args()), Some("501"), input, output).is_err());
        assert!(authenticate(0, args(), Some("501"), -1, output).is_err());
        assert!(authenticate(0, args(), Some("501"), input, -1).is_err());
    }

    #[test]
    fn anonymous_pipe_and_process_exit_are_checked_without_elevation() {
        let (reader, writer) = io::pipe().unwrap();
        assert!(pipe(reader.as_raw_fd()) && pipe(writer.as_raw_fd()));
        assert!(!pipe(-1));
        assert!(!pipe(tempfile::tempfile().unwrap().as_raw_fd()));
        run(&mut Command::new("/bin/cat"), echo).unwrap();
        assert!(
            run(&mut Command::new("/bin/cat"), |_, _| anyhow::bail!(
                "cancelled"
            ))
            .is_err()
        );
        assert!(run(&mut Command::new("/usr/bin/false"), |_, _| Ok(())).is_err());
    }

    #[test]
    fn staging_is_private_and_outside_the_users_chosen_temp_directory() {
        assert!(validate_parent(&tempfile::tempfile().unwrap().metadata().unwrap()).is_err());
        let stage = staging_root().unwrap();
        assert_eq!(
            stage.path().parent().unwrap(),
            crate::staging_parent().unwrap()
        );
        assert_eq!(stage.path().metadata().unwrap().mode() & 0o777, 0o700);
    }

    #[test]
    fn only_a_dedicated_writer_ignores_terminal_interrupts() {
        // Signal disposition is process-wide. Use a disposable child running
        // just this test, without sudo, a password prompt or device access.
        const CHILD: &str = "RUNFOB_TEST_SIGNAL_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "unix::tests::only_a_dedicated_writer_ignores_terminal_interrupts",
                ])
                .env(CHILD, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            return;
        }
        let session = Session {
            effective_uid: 0,
            arguments: vec!["__write-device".into()],
            calling_uid: Some("501".into()),
        };
        session
            .handle(|_, _| {
                assert!(ignore_signal(-1).is_err());
                // SAFETY: raise targets only the current disposable test process.
                assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
                Ok(())
            })
            .unwrap();
    }
}
