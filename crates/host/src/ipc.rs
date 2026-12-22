//! Local console protocol. The one authorized peer can change a small set of
//! preferences, but never sees the profile or a GitHub registration.
use anyhow::{Context, Result, ensure};
use nix::unistd::{Gid, Uid, User, chown};
use runfob_core::{Control, Secret, Snapshot};
use std::fs::{self, Permissions};
use std::io::{Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PATH: &str = "/run/runfob/control.sock";
const MAX_RESPONSE: usize = 8 * 1024 * 1024;

pub(crate) struct Request {
    pub command: Control,
    pub pass: Option<Secret>,
    pub reply: Sender<Snapshot>,
}

fn peer(stream: &UnixStream) -> Result<Uid> {
    #[cfg(target_os = "linux")]
    {
        use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
        Ok(Uid::from_raw(getsockopt(stream, PeerCredentials)?.uid()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::fd::AsRawFd;
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: stream outlives the call. Both pointers refer to writable scalars.
        let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        ensure!(result == 0, "Local client credentials unavailable");
        Ok(Uid::from_raw(uid))
    }
}

fn line(stream: &mut UnixStream, until: Instant, limit: usize) -> Result<Zeroizing<Vec<u8>>> {
    let mut buffer = Zeroizing::new(Vec::with_capacity(limit));
    loop {
        stream.set_read_timeout(Some(
            until
                .checked_duration_since(Instant::now())
                .context("Client deadline")?,
        ))?;
        let mut b = [0];
        stream.read_exact(&mut b)?;
        if b[0] == b'\n' {
            return Ok(buffer);
        }
        ensure!(buffer.len() < limit, "Control message is too long");
        buffer.push(b[0]);
    }
}

fn exchange(stream: &mut UnixStream, uid: Uid, send: &Sender<Request>) -> Result<()> {
    ensure!(peer(stream)? == uid, "Unexpected control peer");
    let until = Instant::now() + Duration::from_secs(2);
    let command = serde_json::from_slice::<Control>(&line(stream, until, 2048)?)?;
    let pass = if command == Control::Save {
        let bytes = line(stream, until, 256)?;
        Some(Secret::new(std::str::from_utf8(&bytes)?))
    } else {
        None
    };
    let (reply, receiver) = mpsc::channel();
    send.send(Request {
        command,
        pass,
        reply,
    })
    .map_err(|_| anyhow::anyhow!("Supervisor stopped"))?;
    let view = receiver.recv_timeout(until.saturating_duration_since(Instant::now()))?;
    let mut data = serde_json::to_vec(&view)?;
    ensure!(
        data.len() < MAX_RESPONSE,
        "Control response exceeds console limit"
    );
    data.push(b'\n');
    let mut remaining = &data[..];
    while !remaining.is_empty() {
        stream.set_write_timeout(Some(
            until
                .checked_duration_since(Instant::now())
                .context("Client deadline")?,
        ))?;
        let sent = stream.write(remaining)?;
        ensure!(sent > 0, "Console disconnected");
        remaining = &remaining[sent..];
    }
    Ok(())
}

fn bind(path: &Path, group: Gid) -> Result<UnixListener> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(meta.file_type().is_socket(), "Unexpected control path");
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    chown(path, None, Some(group))?;
    fs::set_permissions(path, Permissions::from_mode(0o660))?;
    Ok(listener)
}

pub(crate) fn start() -> Result<mpsc::Receiver<Request>> {
    let user = User::from_name("runfob-console")?.context("Missing console account")?;
    ensure!(
        !user.uid.is_root() && user.gid.as_raw() != 0,
        "Unsafe console account"
    );
    let listener = bind(Path::new(PATH), user.gid)?;
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("console".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                match incoming {
                    Ok(mut stream) => {
                        let _ = exchange(&mut stream, user.uid, &send);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
        })?;
    Ok(receive)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_peer_and_bounded_frames() {
        let (send, rx) = mpsc::channel();
        let uid = Uid::current();
        let (mut client, mut server) = UnixStream::pair().unwrap();
        assert!(exchange(&mut server, Uid::from_raw(uid.as_raw() + 1), &send).is_err());
        let client_thread = std::thread::spawn(move || {
            client
                .write_all(b"{\"type\":\"save\"}\ntest fixture only\n")
                .unwrap();
            let mut answer = String::new();
            client.read_to_string(&mut answer).unwrap();
            assert!(answer.ends_with('\n'));
            assert!(!answer.contains("fixture"));
            assert!(serde_json::from_str::<Snapshot>(&answer).unwrap().paused);
        });
        let handler = std::thread::spawn(move || {
            let request = rx.recv().unwrap();
            assert_eq!(request.command, Control::Save);
            assert_eq!(request.pass.unwrap().expose(), "test fixture only");
            request
                .reply
                .send(Snapshot {
                    paused: true,
                    ..Snapshot::default()
                })
                .unwrap();
        });
        exchange(&mut server, uid, &send).unwrap();
        drop(server);
        client_thread.join().unwrap();
        handler.join().unwrap();
        for bad in [
            vec![b'a'; 2049],
            b"bad json\n".to_vec(),
            format!("{{\"type\":\"save\"}}\n{}\n", "a".repeat(257)).into_bytes(),
            b"{\"type\":\"status\"}\n".to_vec(),
        ] {
            let (mut client, mut server) = UnixStream::pair().unwrap();
            client.write_all(&bad).unwrap();
            drop(client);
            assert!(exchange(&mut server, uid, &send).is_err());
        }
    }
    #[test]
    fn socket_cleanup_refuses_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("control");
        drop(bind(&path, Gid::current()).unwrap());
        drop(bind(&path, Gid::current()).unwrap());
        fs::remove_file(&path).unwrap();
        fs::write(&path, "keep").unwrap();
        assert!(bind(&path, Gid::current()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "keep");
    }
}
