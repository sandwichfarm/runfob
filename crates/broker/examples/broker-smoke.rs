//! Trusted image test. Run only through os/host/tests/broker.sh.
//! The key is deliberately invalid, so signing fails before any HTTP request.
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    use anyhow::ensure;
    use nix::unistd::getuid;
    use runfob_broker::{Broker, Error};
    use runfob_core::{Credential, Scope, Secret};
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    const SENTINEL_FD: i32 = 128;
    if std::env::args().nth(1).as_deref() == Some("__broker") {
        ensure!(std::env::args().len() == 2);
        ensure!(std::env::vars_os().next().is_none());
        ensure!(!getuid().is_root());
        // SAFETY: F_GETFD checks a descriptor number without dereferencing data.
        ensure!(unsafe { libc::fcntl(SENTINEL_FD, libc::F_GETFD) } == -1);
        ensure!(std::io::Error::last_os_error().raw_os_error() == Some(libc::EBADF));
        return runfob_broker::serve();
    }

    ensure!(getuid().is_root(), "Run in the disposable test root");
    // SAFETY: duplicate stdin into a new owned descriptor without CLOEXEC.
    // The child checks that even descriptors lacking CLOEXEC were dropped.
    let fd = unsafe { libc::fcntl(0, libc::F_DUPFD, SENTINEL_FD) };
    ensure!(fd == SENTINEL_FD, "Unable to install descriptor sentinel");
    // SAFETY: the successful F_DUPFD call returned a new descriptor.
    let _sentinel = unsafe { OwnedFd::from_raw_fd(fd) };
    let launch = || {
        Broker::start(
            &Scope::Repository {
                owner: "acme".to_owned(),
                repo: "lab".to_owned(),
            },
            &Credential::App {
                client_id: "Iv1.tests".into(),
                installation_id: 5,
                private_key: Secret::new(
                    "-----BEGIN RSA PRIVATE KEY-----\nmalformed-test-fixture\n-----END RSA PRIVATE KEY-----",
                ),
            },
        )
    };
    let mut broker = launch()?;
    ensure!(broker.check_access() == Err(Error::InvalidCredential));
    ensure!(broker.status(0) == Err(Error::InvalidInput));
    drop(broker);

    // Transfer the handle out of the creating thread, keeping the socket open.
    // The kernel must still terminate the child when that thread exits.
    let mut orphan = std::thread::spawn(launch).join().expect("launch thread")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while orphan.status(0) != Err(Error::BrokerStopped) {
        ensure!(Instant::now() < deadline, "Broker survived parent thread");
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("Broker account, private handoff, descriptor cleanup and parent death verified");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Broker image verification requires Linux");
}
