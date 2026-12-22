use super::*;
use runfob_ui::{Run, Step, Worker};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::thread;

fn respond(request: Request, response: Vec<u8>) -> (Result<Snapshot>, String) {
    let (client, mut server) = UnixStream::pair().unwrap();
    let handle = thread::spawn(move || {
        let mut read = BufReader::new(&server);
        let mut line = String::new();
        read.read_line(&mut line).unwrap();
        if line.contains("save") {
            read.read_line(&mut line).unwrap();
        }
        let _ = server.write_all(&response);
        line
    });
    let result = transact(client, request, Instant::now() + TIMEOUT);
    (result, handle.join().unwrap())
}

#[test]
fn status_and_save_use_exactly_one_and_two_lines_respectively() {
    let (res, wire) = respond(Request::status(), b"{\"online\":true}\n".to_vec());
    assert!(res.unwrap().online);
    assert_eq!(wire, "{\"type\":\"status\"}\n");
    let passphrase = "sample unicode – á";
    let request = Request {
        command: Control::Save,
        secret: Some(Zeroizing::new(passphrase.into())),
    };
    let (res, wire) = respond(request, b"{\"message\":\"Saving\"}\n".to_vec());
    assert_eq!(res.unwrap().message, "Saving");
    assert_eq!(wire, format!("{{\"type\":\"save\"}}\n{passphrase}\n"));
}

#[test]
fn invalid_secret_shapes_are_rejected_before_writing() {
    for (command, value) in [
        (Control::Status, Some("incorrect".to_owned())),
        (Control::Save, None),
        (Control::Save, Some(String::new())),
        (Control::Save, Some("raw\nsecret".to_owned())),
        (Control::Save, Some("abc".repeat(90))),
    ] {
        let (client, mut observer) = UnixStream::pair().unwrap();
        let req = Request {
            command,
            secret: value.map(Zeroizing::new),
        };
        let err = transact(client, req, Instant::now() + TIMEOUT).unwrap_err();
        assert!(!err.to_string().contains("secret"));
        assert_eq!(observer.read(&mut [0; 1]).unwrap(), 0);
    }
}

#[test]
fn response_must_be_bounded_json_terminated_by_newline() {
    for malformed in [
        b"{}".to_vec(),
        b"broken\n".to_vec(),
        b"{}\n{}\n".to_vec(),
        vec![b'x'; MAX_SNAPSHOT + 1],
    ] {
        assert!(respond(Request::status(), malformed).0.is_err());
    }
    let mut valid = vec![b' '; MAX_SNAPSHOT - 2];
    valid.extend_from_slice(b"{}\n");
    respond(Request::status(), valid).0.unwrap();
    let (stream, _silent) = UnixStream::pair().unwrap();
    assert!(
        transact(
            stream,
            Request::status(),
            Instant::now() + Duration::from_millis(30)
        )
        .is_err()
    );
    assert!(remaining(Instant::now() - Duration::from_secs(1)).is_err());
}

#[test]
fn terminal_escape_sequences_and_directional_controls_are_stripped() {
    let label = "run\x1b[31m\n\u{202e}…";
    let job = Job {
        name: label.into(),
        ..Job::default()
    };
    let snapshot = Snapshot {
        target: label.into(),
        message: "é".repeat(600),
        labels: vec![label.into()],
        workers: vec![
            Worker {
                note: label.into(),
                job: Some(job.clone()),
                ..Worker::default()
            },
            Worker {
                runner_name: label.into(),
                ..Worker::default()
            },
        ],
        runs: vec![Run {
            job,
            steps: vec![Step {
                name: label.into(),
                ..Step::default()
            }],
            ..Run::default()
        }],
        ..Snapshot::default()
    };
    let mut response = serde_json::to_vec(&snapshot).unwrap();
    response.push(b'\n');
    let clean = respond(Request::status(), response).0.unwrap();
    for text in [
        &clean.target,
        &clean.labels[0],
        &clean.workers[0].note,
        &clean.workers[1].runner_name,
        &clean.workers[0].job.as_ref().unwrap().name,
        &clean.runs[0].job.name,
        &clean.runs[0].steps[0].name,
    ] {
        assert_eq!(text, "run[31m…");
    }
    assert_eq!(clean.message.len(), 512);
}

#[cfg(target_os = "linux")]
#[test]
fn authenticated_connections_send_a_request_only_after_peer_verification() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("control.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        assert_eq!(line, "{\"type\":\"status\"}\n");
        stream.write_all(b"{\"message\":\"verified\"}\n").unwrap();
    });
    let uid = rustix::process::geteuid().as_raw();
    let snap = exchange_with_peer(&path, Request::status(), uid).unwrap();
    assert_eq!(snap.message, "verified");
    server.join().unwrap();
}

#[test]
fn connects_per_request_and_rejects_non_root_linux_peers() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("s");
    assert!(exchange(&path, Request::status()).is_err());
    let listener = UnixListener::bind(&path).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        if !line.is_empty() {
            stream.write_all(b"{}\n").unwrap();
        }
        line
    });
    let result = exchange(&path, Request::status());
    let observed = server.join().unwrap();
    #[cfg(target_os = "linux")]
    {
        let uid = rustix::process::geteuid().as_raw();
        let (client, _) = UnixStream::pair().unwrap();
        assert!(verify_peer(&client, uid).is_ok());
        assert!(verify_peer(&client, uid.wrapping_add(1)).is_err());
        if uid != 0 {
            assert!(result.is_err());
            assert!(observed.is_empty());
            return;
        }
    }
    assert!(result.is_ok());
    assert_eq!(observed, "{\"type\":\"status\"}\n");
}
