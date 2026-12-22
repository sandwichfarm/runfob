use super::*;
use runfob_core::{Outcome, Secret};
use std::io::Write;
use std::thread;

const SENTINEL: &str = "private-integration-fixture-value";

fn scope() -> Scope {
    Scope::Repository {
        owner: "acme".to_owned(),
        repo: "lab".to_owned(),
    }
}

fn token() -> Credential {
    Credential::Token {
        token: Secret::new(SENTINEL),
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(2)
}

// Spawn the test harness itself with an exact test filter. The production API
// cannot change the executable, user, server URL or authentication method.
fn fixture() -> Broker {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args([
        "--exact",
        "tests::fixture_child",
        "--nocapture",
        "--test-threads=1",
    ]);
    command.env("RUNFOB_MUST_NOT_BE_INHERITED", SENTINEL);
    Broker::launch(command, process::Identity::current(), &scope(), &token()).unwrap()
}

#[test]
fn fixture_child() {
    // When run as a normal test, stdin isn't the private child socket.
    let Ok(stream) = process::inherited() else {
        return;
    };
    assert!(std::env::var_os("RUNFOB_MUST_NOT_BE_INHERITED").is_none());
    assert!(std::env::var_os("HOME").is_none());
    assert!(std::env::args().all(|arg| !arg.contains(SENTINEL)));
    assert_eq!(std::env::current_dir().unwrap(), std::path::Path::new("/"));
    frame::write(&stream, &true, deadline()).unwrap();
    let (target, credential): (Scope, Credential) =
        frame::read(&stream, Some(deadline())).unwrap().unwrap();
    assert_eq!(target, scope());
    let Credential::Token { token } = credential else {
        panic!("wrong credential type")
    };
    assert!(token.expose() == SENTINEL);
    reply(&stream, Ok(())).unwrap();
    while let Some(req) = frame::read(&stream, None).unwrap() {
        match req {
            Request::Check => reply(&stream, Ok(())).unwrap(),
            Request::Create { name, labels } => {
                if name == "disconnect" {
                    return;
                }
                assert_eq!(labels, vec!["linux"]);
                reply(
                    &stream,
                    Ok(Registration {
                        id: 99,
                        name,
                        config: Secret::new("one-use"),
                    }),
                )
                .unwrap();
            }
            Request::Status { id } => {
                if id == 0 {
                    reply::<Option<Runner>>(
                        &stream,
                        Err(Error::RateLimited(Duration::from_secs(19))),
                    )
                    .unwrap();
                } else {
                    reply(
                        &stream,
                        Ok(Some(Runner {
                            id,
                            name: "slot".to_owned(),
                            online: true,
                            busy: false,
                        })),
                    )
                    .unwrap();
                }
            }
            Request::Find { name } => {
                if name == "stall" {
                    // Simulate a stuck broker. The parent must time out, close
                    // the channel and reap the child before sending again.
                    let _ = frame::read::<Request>(&stream, None);
                    return;
                }
                reply(&stream, Ok(None::<Runner>)).unwrap();
            }
            Request::RemoveIdle { id, name } => {
                assert_eq!((id, name.as_str()), (99, "slot"));
                reply::<()>(&stream, Err(Error::Busy)).unwrap();
            }
            Request::Job {
                hint,
                runner_id,
                runner_name,
            } => {
                assert_eq!((runner_id, runner_name.as_str()), (99, "slot"));
                reply(
                    &stream,
                    Ok(Some(JobReport {
                        job: hint,
                        outcome: Outcome::Passed,
                        steps: Vec::new(),
                        completed: true,
                    })),
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn private_subprocess_preserves_types_and_cleans_up() {
    let mut child = fixture();
    child.check_access().unwrap();
    let item = child.create("slot", &["linux".to_owned()]).unwrap();
    assert_eq!(item.id, 99);
    assert_eq!(item.name, "slot");
    assert_eq!(item.config.expose(), "one-use");
    assert_eq!(
        child.status(0).unwrap_err().cooldown(),
        Some(Duration::from_secs(19))
    );
    assert!(child.status(99).unwrap().unwrap().online);
    assert_eq!(child.find("missing"), Ok(None));
    assert_eq!(child.remove_idle(99, "slot"), Err(Error::Busy));
    let hint = Job {
        job_id: 501,
        ..Job::default()
    };
    let result = child.job(&hint, 99, "slot").unwrap().unwrap();
    assert_eq!(result.job.job_id, 501);
    assert_eq!(result.outcome, Outcome::Passed);
    assert!(result.completed);
    let pid = child.child.as_ref().unwrap().id();
    drop(child);
    assert_eq!(
        nix::sys::wait::waitpid(
            nix::unistd::Pid::from_raw(pid as i32),
            Some(nix::sys::wait::WaitPidFlag::WNOHANG)
        ),
        Err(nix::errno::Errno::ECHILD)
    );
}

#[test]
fn interrupted_registration_is_uncertain_and_never_resent() {
    let mut child = fixture();
    assert!(child.create("disconnect", &[]).unwrap_err().uncertain());
    assert_eq!(child.check_access(), Err(Error::BrokerStopped));
    assert_eq!(child.status(99), Err(Error::BrokerStopped));
    assert_eq!(child.create("slot", &[]).unwrap_err(), Error::BrokerStopped);
    assert_eq!(
        child.job(&Job::default(), 99, "slot").unwrap_err(),
        Error::BrokerStopped
    );
    assert!(child.child.is_none());
}

#[test]
fn deadline_retires_stalled_subprocess() {
    let mut child = fixture();
    child.timeout = Duration::from_millis(100);
    let start = Instant::now();
    assert_eq!(child.find("stall"), Err(Error::BrokerStopped));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(child.child.is_none());
}

#[test]
fn broken_child_fails_closed_before_writing_credentials() {
    let result = Broker::launch(
        Command::new("/usr/bin/false"),
        process::Identity::current(),
        &scope(),
        &token(),
    );
    assert!(result.is_err());
    let invalid = Credential::Token {
        token: Secret::new("contains a space"),
    };
    let result = Broker::launch(
        Command::new("/usr/bin/false"),
        process::Identity::current(),
        &scope(),
        &invalid,
    );
    assert!(result.is_err());
    assert!(Broker::start(&scope(), &invalid).is_err());
    assert!(serve().is_err());
}

#[test]
fn invalid_handshake_returns_only_a_typed_error() {
    let (parent, child) = UnixStream::pair().unwrap();
    let thread = thread::spawn(move || serve_client(&child));
    assert_eq!(
        frame::read::<bool>(&parent, Some(deadline())).unwrap(),
        Some(true)
    );
    let invalid = Credential::Token {
        token: Secret::new(format!("{SENTINEL} invalid")),
    };
    frame::write(&parent, &(scope(), invalid), deadline()).unwrap();
    assert_eq!(
        frame::read::<GitHubResult<()>>(&parent, Some(deadline())).unwrap(),
        Some(Err(Error::InvalidCredential))
    );
    let err = thread.join().unwrap().unwrap_err();
    assert!(!format!("{err:?}").contains(SENTINEL));
}

#[test]
fn request_dispatch_uses_local_validation_without_a_network() {
    // Deliberately malformed RSA content passes the outer profile framing,
    // yet the real client cannot mint a JWT, so HTTP can never be attempted.
    let invalid = Credential::App {
        client_id: "Iv1.tests".into(),
        installation_id: 5,
        private_key: Secret::new(
            "-----BEGIN RSA PRIVATE KEY-----\nmalformed-test-fixture\n-----END RSA PRIVATE KEY-----",
        ),
    };
    let (socket, worker) = UnixStream::pair().unwrap();
    let thread = thread::spawn(move || serve_client(&worker));
    assert_eq!(
        frame::read::<bool>(&socket, Some(deadline())).unwrap(),
        Some(true)
    );
    frame::write(&socket, &(scope(), invalid), deadline()).unwrap();
    assert_eq!(
        frame::read::<GitHubResult<()>>(&socket, Some(deadline())).unwrap(),
        Some(Ok(()))
    );
    for op in [
        Request::Check,
        Request::Create {
            name: "worker".into(),
            labels: vec![],
        },
        Request::Status { id: 0 },
        Request::Find { name: "".into() },
        Request::RemoveIdle {
            id: 0,
            name: "".into(),
        },
        Request::Job {
            hint: Job::default(),
            runner_id: 0,
            runner_name: "".into(),
        },
    ] {
        frame::write(&socket, &op, deadline()).unwrap();
        let reply: GitHubResult<()> = frame::read(&socket, Some(deadline())).unwrap().unwrap();
        assert!(matches!(
            reply,
            Err(Error::InvalidCredential | Error::InvalidInput)
        ));
    }
    drop(socket);
    thread.join().unwrap().unwrap();
}

#[test]
fn framing_rejects_malformed_and_oversized_input_without_echo() {
    for payload in [
        vec![0, 0, 0, 0],
        vec![255, 255, 255, 255],
        vec![0, 0],
        vec![0, 0, 0, 4, b'a'],
        {
            let mut v = (SENTINEL.len() as u32).to_be_bytes().to_vec();
            v.extend_from_slice(SENTINEL.as_bytes());
            v
        },
    ] {
        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(&payload).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let err = frame::read::<bool>(&server, Some(deadline())).unwrap_err();
        assert!(!format!("{err:?}").contains(SENTINEL));
    }
    let (client, _server) = UnixStream::pair().unwrap();
    assert!(frame::write(&client, &"a".repeat(300_000), deadline()).is_err());
    assert!(frame::read::<bool>(&client, Some(Instant::now())).is_err());
    let map = std::collections::BTreeMap::from([(vec![1, 2], SENTINEL)]);
    let err = frame::write(&client, &map, deadline()).unwrap_err();
    assert!(!format!("{err:?}").contains(SENTINEL));
}
