//! Local console protocol. The one authorized peer can change a small set of
//! preferences, but never sees the profile or a GitHub registration.
use anyhow::{Context, Result, bail, ensure};
use nix::fcntl::{FcntlArg, FdFlag, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::socket::{AddressFamily, SockFlag, SockType, UnixAddr, connect, socket};
use nix::unistd::{Gid, Uid, User, chown};
use runfob_core::{Control, Secret, Snapshot};
use std::fs::{self, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PATH: &str = "/run/runfob/control.sock";
const ACCOUNT: &str = "runfob-console";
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
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: stream outlives the call. Both pointers refer to writable scalars.
        let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        ensure!(result == 0, "Local client credentials unavailable");
        Ok(Uid::from_raw(uid))
    }
}

fn wait(stream: &UnixStream, flags: PollFlags, until: Instant) -> Result<()> {
    let remaining = until
        .checked_duration_since(Instant::now())
        .context("Client deadline")?;
    let millis = remaining.as_millis().clamp(1, u16::MAX.into()) as u16;
    let mut fds = [PollFd::new(stream.as_fd(), flags)];
    ensure!(poll(&mut fds, millis)? > 0, "Client deadline");
    Ok(())
}

fn line(stream: &mut UnixStream, until: Instant, limit: usize) -> Result<Zeroizing<Vec<u8>>> {
    // No read-ahead into a passphrase or unbounded allocation while waiting
    // for a newline. A fragmented line still has the same absolute deadline.
    let mut buffer = Zeroizing::new(vec![0; limit + 1]);
    for index in 0..=limit {
        wait(stream, PollFlags::POLLIN, until)?;
        stream.read_exact(&mut buffer[index..=index])?;
        if buffer[index] == b'\n' {
            buffer.truncate(index);
            return Ok(buffer);
        }
    }
    bail!("Control message is too long")
}

// False means the supervisor has gone away. Other connection errors are
// scoped to this client and must not take down the control listener.
fn exchange(stream: &mut UnixStream, uid: Uid, send: &SyncSender<Request>) -> Result<bool> {
    ensure!(peer(stream)? == uid, "Unexpected control peer");
    stream.set_nonblocking(true)?;
    let until = Instant::now() + Duration::from_secs(2);
    let command = serde_json::from_slice::<Control>(&line(stream, until, 2048)?)
        .map_err(|_| anyhow::anyhow!("Invalid control command"))?;
    let pass = if command == Control::Save {
        let bytes = line(stream, until, 256)?;
        ensure!(!bytes.is_empty(), "Missing USB passphrase");
        Some(Secret::new(std::str::from_utf8(&bytes)?))
    } else {
        None
    };
    let (reply, receiver) = mpsc::channel();
    match send.try_send(Request {
        command,
        pass,
        reply,
    }) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => bail!("Supervisor busy"),
        Err(TrySendError::Disconnected(_)) => return Ok(false),
    }
    let view = receiver.recv_timeout(until.saturating_duration_since(Instant::now()))?;
    let mut data = serde_json::to_vec(&view)?;
    ensure!(
        data.len() < MAX_RESPONSE,
        "Control response exceeds console limit"
    );
    data.push(b'\n');
    let mut remaining = &data[..];
    while !remaining.is_empty() {
        wait(stream, PollFlags::POLLOUT, until)?;
        let sent = stream.write(remaining)?;
        ensure!(sent > 0, "Console disconnected");
        remaining = &remaining[sent..];
    }
    Ok(true)
}

fn in_use(path: &Path) -> Result<bool> {
    // A listener with a full queue is live. A blocking connect could strand
    // a restarting supervisor indefinitely in that case.
    let flags = SockFlag::empty();
    let fd = socket(AddressFamily::Unix, SockType::Stream, flags, None)?;
    fcntl(&fd, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    fcntl(&fd, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    Ok(!matches!(
        connect(fd.as_raw_fd(), &UnixAddr::new(path)?),
        Err(nix::errno::Errno::ECONNREFUSED)
    ))
}

fn remove_stale(path: &Path, meta: &fs::Metadata) -> Result<()> {
    let current = fs::symlink_metadata(path)?;
    ensure!(
        current.file_type().is_socket()
            && current.dev() == meta.dev()
            && current.ino() == meta.ino(),
        "Control path changed"
    );
    fs::remove_file(path)?;
    Ok(())
}

fn bind(path: &Path, group: Gid) -> Result<UnixListener> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(meta.file_type().is_socket(), "Unexpected control path");
        // A concurrent fork may hold a copy of the old listener until exec.
        // Only a refused connection confirms that the socket is stale.
        if in_use(path)? {
            std::thread::sleep(Duration::from_millis(50));
            ensure!(!in_use(path)?, "Control socket in use");
        }
        remove_stale(path, &meta)?;
    }
    let listener = UnixListener::bind(path)?;
    chown(path, None, Some(group))?;
    fs::set_permissions(path, Permissions::from_mode(0o660))?;
    Ok(listener)
}

fn account(user: Option<User>) -> Result<(Uid, Gid)> {
    let user = user.context("Missing console account")?;
    ensure!(
        !user.uid.is_root() && user.gid.as_raw() != 0,
        "Unsafe console account"
    );
    Ok((user.uid, user.gid))
}

fn serve(connection: io::Result<UnixStream>, uid: Uid, send: &SyncSender<Request>) -> bool {
    match connection {
        Ok(mut stream) => !matches!(exchange(&mut stream, uid, send), Ok(false)),
        Err(error) => {
            if error.kind() != io::ErrorKind::Interrupted {
                std::thread::sleep(Duration::from_millis(100));
            }
            true
        }
    }
}

fn listen(path: &Path, (uid, gid): (Uid, Gid)) -> Result<mpsc::Receiver<Request>> {
    let listener = bind(path, gid)?;
    // Bound the queue if the supervisor stalls. At most one command, including
    // any save passphrase, can wait for the next iteration of the event loop.
    let (send, receive) = mpsc::sync_channel(1);
    let task = move || {
        for connection in listener.incoming() {
            if !serve(connection, uid, &send) {
                break;
            }
        }
    };
    std::thread::Builder::new()
        .name("console".into())
        .spawn(task)?;
    Ok(receive)
}

pub(crate) fn start() -> Result<mpsc::Receiver<Request>> {
    listen(Path::new(PATH), account(User::from_name(ACCOUNT)?)?)
}

#[cfg(test)]
mod tests;
