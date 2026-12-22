use super::*;
use runfob_core::{Credential, Scope};
use runfob_github::{Client, Error};
use std::{fs, os::unix::fs::PermissionsExt};

impl Endpoint for Client {
    const METHODS: Methods<Self> = Methods {
        register: Self::create,
        inspect: Self::status,
        find: Self::find,
        retire: Self::remove_idle,
        report: Self::job,
    };
}

fn operations() -> Operations {
    let client = Client::new(
        &Scope::Repository { owner: "acme".to_owned(), repo: "lab".to_owned() },
        &Credential::App {
            client_id: "Iv1.fixture".to_owned(),
            installation_id: 7,
            private_key: Secret::new("-----BEGIN RSA PRIVATE KEY-----\nmalformed-test-fixture\n-----END RSA PRIVATE KEY-----"),
        },
    ).unwrap();
    Operations::start(client).unwrap()
}

fn next(ops: &Operations) -> Event {
    ops.events.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn fixture() -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("slot");
    fs::write(
        &file,
        r#"#!/bin/sh
set -eu
test "$#" -ge 2
test "$PWD" = /
test -z "${HOME:-}"
case "$1" in
prepare) test "$2" = 2 ;;
launch) test "$#" = 2 && test "$(cat)" = fixture ;;
poll) if [ "$2" = 8 ]; then printf 'bad'; else printf '%s' '{"2":{"state":"busy","cpu_usec":150000}}'; fi ;;
cleanup) exit 1 ;;
slow) sleep 5 ;;
closed) exec 1>&-; sleep 5 ;;
orphan)
    (
        trap '' HUP
        i=0
        while [ "$i" -lt 100 ]; do
            if [ -f "$0.signal" ]; then touch "$0.orphan"; exit 0; fi
            sleep 0.1
            i=$((i + 1))
        done
    ) &
    exit 0 ;;
early) exec 0<&-; sleep 1 ;;
bulk) head -c 131072 /dev/zero; wc -c >/dev/null ;;
long) head -c 150000 /dev/zero ;;
esac
"#,
    ).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
    (dir, file.to_str().unwrap().to_owned())
}

#[test]
fn actor_serializes_requests_and_replies_without_network_access() {
    // All inputs fail validation before HTTP. Each result must retain its
    // own slot or runner ID, including an optional job report.
    let ops = operations();
    for request in [
        Request::Register(1, "".into(), vec![]),
        Request::Inspect(2, 0),
        Request::Find(3, "".into()),
        Request::Retire(4, 0, "worker".into()),
        Request::Report(55, "worker".into(), Job::default()),
    ] {
        ops.submit(Action::Api(request)).unwrap();
    }
    assert!(matches!(
        next(&ops),
        Event::Api(Reply::Registered(1, Err(Error::InvalidInput)))
    ));
    assert!(matches!(
        next(&ops),
        Event::Api(Reply::Inspected(2, Err(Error::InvalidInput)))
    ));
    assert!(matches!(
        next(&ops),
        Event::Api(Reply::Found(3, Err(Error::InvalidInput)))
    ));
    assert!(matches!(
        next(&ops),
        Event::Api(Reply::Retired(4, Err(Error::InvalidInput)))
    ));
    assert!(matches!(
        next(&ops),
        Event::Api(Reply::Report(55, Err(Error::InvalidInput)))
    ));
}

#[test]
fn bounded_slot_call_and_secret_transfer() {
    let (_directory, helper) = fixture();
    let ops = operations();
    let run = |action| {
        ops.dispatch(&helper, action).unwrap();
        next(&ops)
    };
    assert!(matches!(run(Action::Prepare(2)), Event::Prepared(2, true)));
    assert!(matches!(run(Action::Cleanup(2)), Event::Cleaned(2, false)));
    assert!(matches!(
        run(Action::Launch(2, Secret::new("fixture"))),
        Event::Launched(2, true)
    ));
    let Event::Polled(slots, map) = run(Action::Poll(vec![2, 3])) else {
        panic!()
    };
    assert_eq!(slots, [2, 3]);
    assert_eq!(map[&2].cpu_usec, Some(150000));
    assert!(matches!(run(Action::Poll(vec![8])), Event::Polled(_, map) if map.is_empty()));
}

#[test]
fn descendants_never_hold_the_actor_open() {
    let (_directory, helper) = fixture();
    // A successful leader leaves a descendant holding stdout. Its process
    // group must be gone before the following slow operation times out.
    invoke(&helper, "orphan", &[2], None, Duration::from_secs(5)).unwrap();
    fs::write(format!("{helper}.signal"), "").unwrap();
    for operation in ["slow", "closed", "early", "long"] {
        let secret = (operation == "early").then(|| Secret::new("fixture".repeat(20_000)));
        let start = Instant::now();
        let error =
            invoke(&helper, operation, &[2], secret, Duration::from_millis(300)).unwrap_err();
        assert!(!format!("{error:?}").contains("fixture"));
        assert!(start.elapsed() < Duration::from_secs(3));
    }
    assert!(!std::path::Path::new(&format!("{helper}.orphan")).exists());
}

#[test]
fn only_backpressure_is_recoverable() {
    assert_eq!(ready(Ok(7usize)).unwrap(), Some(7));
    assert_eq!(
        ready::<usize>(Err(io::ErrorKind::WouldBlock.into())).unwrap(),
        None
    );
    assert!(ready::<usize>(Err(io::ErrorKind::BrokenPipe.into())).is_err());
}

#[test]
fn simultaneous_full_pipes_make_progress() {
    let (_directory, helper) = fixture();
    let bytes = invoke(
        &helper,
        "bulk",
        &[2],
        Some(Secret::new("a".repeat(96 * 1024))),
        Duration::from_secs(3),
    )
    .unwrap();
    assert_eq!(bytes.len(), OUTPUT_LIMIT);
    assert!(
        invoke(
            "/missing/runfob-helper",
            "prepare",
            &[2],
            None,
            Duration::from_secs(1)
        )
        .is_err()
    );
}
