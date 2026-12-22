//! One request and one response at a time. No process-wide or filesystem IPC.
//! Read and write limits cover the whole frame, including a slow peer.
use anyhow::{Context, Result, bail, ensure};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::socket::{MsgFlags, recv};
use serde::{Serialize, de::DeserializeOwned};
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const MAX_BYTES: usize = 256 * 1024;
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);

fn remaining(end: Instant) -> Result<Duration> {
    end.checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .context("Broker deadline expired")
}

pub(super) fn write<T: Serialize>(mut socket: &UnixStream, value: &T, end: Instant) -> Result<()> {
    let payload = Zeroizing::new(
        serde_json::to_vec(value).map_err(|_| anyhow::anyhow!("Cannot encode broker message"))?,
    );
    ensure!(payload.len() <= MAX_BYTES, "Broker message too large");
    let prefix = (payload.len() as u32).to_be_bytes();
    for mut bytes in [prefix.as_slice(), payload.as_slice()] {
        while !bytes.is_empty() {
            socket.set_write_timeout(Some(remaining(end)?))?;
            let n = socket.write(bytes)?;
            ensure!(n > 0, "Broker socket closed");
            bytes = &bytes[n..];
        }
    }
    Ok(())
}

pub(super) fn read<T: DeserializeOwned>(
    socket: &UnixStream,
    deadline: Option<Instant>,
) -> Result<Option<T>> {
    // The child can wait indefinitely between complete requests. Once the first
    // byte arrives, a broken or partial frame cannot strand the broker.
    let mut prefix = [0; 4];
    let n = receive(socket, &mut prefix, deadline)?;
    if n == 0 {
        return Ok(None);
    }
    let end = deadline.unwrap_or_else(|| Instant::now() + FRAME_TIMEOUT);
    read_all(socket, &mut prefix[n..], end)?;
    let len = u32::from_be_bytes(prefix) as usize;
    ensure!(
        (1..=MAX_BYTES).contains(&len),
        "Invalid broker message length"
    );
    let mut body = Zeroizing::new(vec![0; len]);
    read_all(socket, &mut body, end)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| anyhow::anyhow!("Malformed broker message"))
}

fn receive(socket: &UnixStream, buf: &mut [u8], deadline: Option<Instant>) -> Result<usize> {
    // Darwin can reject a timeout change after the peer closes even when its
    // final reply is still queued. Poll without changing shared socket options.
    let flags = if let Some(end) = deadline {
        let mut fds = [PollFd::new(socket.as_fd(), PollFlags::POLLIN)];
        let millis = remaining(end)?.as_millis().clamp(1, u16::MAX.into()) as u16;
        ensure!(poll(&mut fds, millis)? > 0, "Broker deadline expired");
        MsgFlags::MSG_DONTWAIT
    } else {
        MsgFlags::empty()
    };
    Ok(recv(socket.as_raw_fd(), buf, flags)?)
}

fn read_all(socket: &UnixStream, mut buf: &mut [u8], end: Instant) -> Result<()> {
    while !buf.is_empty() {
        let n = receive(socket, buf, Some(end))?;
        if n == 0 {
            bail!("Incomplete broker message")
        }
        buf = &mut buf[n..];
    }
    Ok(())
}
