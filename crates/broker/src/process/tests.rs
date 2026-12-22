use super::*;
use nix::unistd::{Gid, Uid};
use std::os::unix::net::UnixListener;

#[test]
fn only_non_root_account_with_matching_primary_group_is_eligible() {
    let mut user = User::from_uid(Uid::from_raw(0)).unwrap().unwrap();
    let mut group = Group::from_gid(Gid::from_raw(0)).unwrap().unwrap();
    assert!(Identity::check(Some(user.clone()), None).is_err());
    assert!(Identity::check(None, Some(group.clone())).is_err());
    assert!(Identity::check(Some(user.clone()), Some(group.clone())).is_err());
    user.uid = Uid::from_raw(120);
    assert!(Identity::check(Some(user.clone()), Some(group.clone())).is_err());
    user.gid = Gid::from_raw(120);
    assert!(Identity::check(Some(user.clone()), Some(group.clone())).is_err());
    group.gid = user.gid;
    let valid = Identity::check(Some(user), Some(group)).unwrap();
    assert_eq!((valid.uid, valid.gid), (120, 120));
}

#[test]
fn a_named_socket_is_not_a_private_pair() {
    let path = std::env::temp_dir().join(format!("runfob-broker-{}.sock", std::process::id()));
    let listener = UnixListener::bind(&path).unwrap();
    let socket = UnixStream::connect(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert!(check_socket(socket).is_err());
    drop(listener);
}

#[test]
fn untrusted_process_cannot_authenticate_itself() {
    let (left, right) = UnixStream::pair().unwrap();
    let wrong = Identity {
        uid: u32::MAX,
        gid: u32::MAX,
    };
    assert!(wrong.verify(left).is_err());
    #[cfg(target_os = "linux")]
    assert!(Identity::current().verify(right).is_err());
    #[cfg(not(target_os = "linux"))]
    assert_eq!(
        Identity::current().verify(right).is_ok(),
        // SAFETY: ask only for a count, with no output buffer.
        unsafe { libc::getgroups(0, std::ptr::null_mut()) } == 0
    );
}

// Run kernel hardening in a separate process. It changes dumpability and file
// descriptor flags, so it must not run inside the parallel test harness.
#[test]
fn reject_unprivileged_handoff() {
    if std::env::var_os("RUNFOB_TEST_HANDOFF").is_some() {
        assert!(inherited().is_ok());
        #[cfg(target_os = "linux")]
        protect_fds().unwrap();
        #[cfg(not(target_os = "linux"))]
        {
            let mut protect = protect_fds(128);
            protect().unwrap();
            assert!(check_fd(Err(nix::errno::Errno::EPERM)).is_err());
        }
        assert!(authenticated().is_err());
        #[cfg(target_os = "linux")]
        {
            use nix::sys::{prctl, signal::Signal};
            assert!(prctl::get_no_new_privs().unwrap());
            assert!(!prctl::get_dumpable().unwrap());
            assert_eq!(prctl::get_pdeathsig().unwrap(), Some(Signal::SIGKILL));
        }
        return;
    }
    let (_parent, child) = UnixStream::pair().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "process::tests::reject_unprivileged_handoff",
            "--nocapture",
        ])
        .env("RUNFOB_TEST_HANDOFF", "1")
        .stdin(Stdio::from(OwnedFd::from(child)))
        .status()
        .unwrap();
    assert!(status.success());
}
