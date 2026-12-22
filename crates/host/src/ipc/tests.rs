use super::*;
use std::net::Shutdown;
use std::os::unix::fs::symlink;

const STATUS: &[u8] = b"{\"type\":\"status\"}\n";

fn client(request: &[u8]) -> (UnixStream, UnixStream) {
    let (mut client, server) = UnixStream::pair().unwrap();
    client.write_all(request).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    (client, server)
}

#[test]
fn exact_peer_and_bounded_frames() {
    let (send, rx) = mpsc::sync_channel(1);
    let uid = Uid::current();
    let (mut client, mut server) = client(b"{\"type\":\"save\"}\ntest fixture only\n");
    assert!(exchange(&mut server, Uid::from_raw(uid.as_raw() + 1), &send).is_err());
    let handler = std::thread::spawn(move || {
        let request = rx.recv().unwrap();
        assert_eq!(request.command, Control::Save);
        assert!(request.pass.unwrap().expose() == "test fixture only");
        request
            .reply
            .send(Snapshot {
                paused: true,
                ..Snapshot::default()
            })
            .unwrap();
    });
    assert!(exchange(&mut server, uid, &send).unwrap());
    drop(server);
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert!(answer.ends_with('\n'));
    assert!(!answer.contains("fixture"));
    assert!(serde_json::from_str::<Snapshot>(&answer).unwrap().paused);
    handler.join().unwrap();
}

#[test]
fn malformed_or_incomplete_requests_cannot_reach_the_supervisor() {
    let (send, receive) = mpsc::sync_channel(1);
    for bad in [
        vec![b'a'; 2049],
        b"{\"type\":\"sensitive\"}\n".to_vec(),
        b"{\"type\":\"save\"}\n".to_vec(),
        b"{\"type\":\"save\"}\n\n".to_vec(),
        b"{\"type\":\"save\"}\n\xff\n".to_vec(),
        format!("{{\"type\":\"save\"}}\n{}\n", "a".repeat(257)).into_bytes(),
    ] {
        let (_client, mut server) = client(&bad);
        let error = exchange(&mut server, Uid::current(), &send).unwrap_err();
        assert!(!format!("{error:?}").contains("sensitive"));
        assert!(matches!(receive.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }
}

#[test]
fn the_deadline_applies_to_the_complete_line() {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    client.write_all(b"abcd\npartial").unwrap();
    let until = Instant::now() + Duration::from_secs(1);
    assert_eq!(&line(&mut server, until, 4).unwrap()[..], b"abcd");
    assert!(line(&mut server, Instant::now() + Duration::from_millis(30), 32).is_err());
    assert!(line(&mut server, Instant::now(), 32).is_err());
}

#[test]
fn a_stalled_or_disconnected_supervisor_cannot_accumulate_commands() {
    let (send, rx) = mpsc::sync_channel(1);
    let (reply, _) = mpsc::channel();
    send.try_send(Request {
        command: Control::Status,
        pass: None,
        reply,
    })
    .unwrap();
    let (_client, mut server) = client(STATUS);
    assert!(exchange(&mut server, Uid::current(), &send).is_err());
    drop(rx);
    let (_client, mut server) = client(STATUS);
    assert!(!exchange(&mut server, Uid::current(), &send).unwrap());
}

#[test]
fn a_large_snapshot_crosses_the_socket_in_order() {
    let (send, receive) = mpsc::sync_channel::<Request>(1);
    let (mut client, mut server) = client(STATUS);
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let handler = std::thread::spawn(move || exchange(&mut server, Uid::current(), &send));
    let request = receive.recv_timeout(Duration::from_secs(2)).unwrap();
    let message = "runfob ".repeat(100_000);
    request
        .reply
        .send(Snapshot {
            message: message.clone(),
            ..Snapshot::default()
        })
        .unwrap();
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).unwrap();
    assert!(handler.join().unwrap().unwrap());
    assert_eq!(bytes.last(), Some(&b'\n'));
    assert!(serde_json::from_slice::<Snapshot>(&bytes).unwrap().message == message);
}

#[test]
fn oversized_responses_are_never_sent() {
    let (send, rx) = mpsc::sync_channel::<Request>(1);
    let (mut client, mut server) = client(STATUS);
    let handler = std::thread::spawn(move || {
        let request = rx.recv().unwrap();
        assert!(request.pass.is_none());
        request
            .reply
            .send(Snapshot {
                message: "x".repeat(MAX_RESPONSE),
                ..Snapshot::default()
            })
            .unwrap();
    });
    assert!(exchange(&mut server, Uid::current(), &send).is_err());
    drop(server);
    let mut answer = Vec::new();
    assert_eq!(client.read_to_end(&mut answer).unwrap(), 0);
    handler.join().unwrap();
}

#[test]
fn socket_cleanup_refuses_other_files_and_live_listeners() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("control");
    let listener = bind(&path, Gid::current()).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o660
    );
    assert!(bind(&path, Gid::current()).is_err());
    drop(listener);
    // Another parallel test can still hold the old socket between fork
    // and exec. Establish a truly stale listener before testing recovery.
    let deadline = Instant::now() + Duration::from_secs(2);
    while in_use(&path).unwrap() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(bind(&path, Gid::current()).unwrap());
    let previous = fs::symlink_metadata(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let target = dir.path().join("keep");
    fs::write(&target, "keep").unwrap();
    symlink(&target, &path).unwrap();
    assert!(remove_stale(&path, &previous).is_err());
    assert!(bind(&path, Gid::current()).is_err());
    assert!(bind(&target, Gid::current()).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "keep");
}

#[test]
fn console_must_have_a_non_root_identity() {
    if User::from_name(ACCOUNT).unwrap().is_none() {
        assert!(start().is_err());
    }
    assert!(account(None).is_err());
    let mut user = User::from_uid(Uid::from_raw(0)).unwrap().unwrap();
    assert!(account(Some(user.clone())).is_err());
    user.uid = Uid::from_raw(123);
    user.gid = Gid::from_raw(0);
    assert!(account(Some(user.clone())).is_err());
    user.gid = Gid::from_raw(321);
    assert_eq!(
        account(Some(user)).unwrap(),
        (Uid::from_raw(123), Gid::from_raw(321))
    );
}

#[test]
fn listener_recovers_from_client_errors_and_exits_with_supervisor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("control");
    let requests = listen(&path, (Uid::current(), Gid::current())).unwrap();
    let call = |data: &[u8]| {
        let mut client = UnixStream::connect(&path).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        client.write_all(data).unwrap();
        client
    };
    drop(call(b"bad request\n"));
    let mut client = call(STATUS);
    let request = requests.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(request.command, Control::Status);
    assert!(request.pass.is_none());
    request.reply.send(Snapshot::default()).unwrap();
    let mut data = Vec::new();
    client.read_to_end(&mut data).unwrap();
    assert!(serde_json::from_slice::<Snapshot>(&data).is_ok());
    drop(requests);
    let mut disconnected = call(STATUS);
    assert_eq!(disconnected.read(&mut [0]).unwrap(), 0);

    let (send, _rx) = mpsc::sync_channel(1);
    for kind in [io::ErrorKind::Interrupted, io::ErrorKind::ConnectionAborted] {
        assert!(serve(Err(kind.into()), Uid::current(), &send));
    }
}
