//! Exactly one bounded, deadline-limited request per connection. Only Save
//! sends a second line. It never passes through serde or a debug formatter.
use anyhow::{Context, Result, ensure};
use runfob_ui::{Control, Job, Snapshot, display_text};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use socket2::{Domain, SockAddr, Socket, Type};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const CONTROL: &str = "/run/runfob/control.sock";
pub const MAX_SECRET: usize = 256;
const MAX_SNAPSHOT: usize = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);

pub struct Request {
    pub command: Control,
    pub secret: Option<Zeroizing<String>>,
}

impl Request {
    pub fn status() -> Self {
        Self {
            command: Control::Status,
            secret: None,
        }
    }
}

fn remaining(until: Instant) -> Result<Duration> {
    let timeout = until.saturating_duration_since(Instant::now());
    ensure!(!timeout.is_zero(), "Supervisor timeout");
    Ok(timeout)
}

#[cfg(target_os = "linux")]
fn verify_peer(stream: &UnixStream, expected_uid: u32) -> Result<()> {
    let peer = rustix::net::sockopt::socket_peercred(stream)?;
    ensure!(peer.uid.as_raw() == expected_uid, "Untrusted supervisor");
    Ok(())
}

pub fn exchange(path: &Path, request: Request) -> Result<Snapshot> {
    exchange_with_peer(path, request, 0)
}

fn exchange_with_peer(path: &Path, request: Request, _expected_uid: u32) -> Result<Snapshot> {
    let until = Instant::now() + TIMEOUT;
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    socket.connect_timeout(&SockAddr::unix(path)?, remaining(until)?)?;
    let stream = UnixStream::from(std::os::fd::OwnedFd::from(socket));
    #[cfg(target_os = "linux")]
    verify_peer(&stream, _expected_uid)?;
    transact(stream, request, until)
}

fn transact(mut stream: UnixStream, request: Request, until: Instant) -> Result<Snapshot> {
    let Request { command, secret } = request;
    ensure!(
        matches!(command, Control::Save) == secret.is_some(),
        "Invalid save request"
    );
    if let Some(value) = &secret {
        ensure!(
            !value.is_empty() && value.len() <= MAX_SECRET && !value.chars().any(char::is_control),
            "Invalid passphrase"
        );
    }
    let mut payload = serde_json::to_vec(&command)?;
    payload.push(b'\n');
    stream
        .set_write_timeout(Some(remaining(until)?))
        .context("Configuring control write deadline")?;
    stream
        .write_all(&payload)
        .context("Sending supervisor request")?;
    if let Some(value) = secret {
        stream
            .set_write_timeout(Some(remaining(until)?))
            .context("Configuring control write deadline")?;
        stream.write_all(value.as_bytes())?;
        stream.write_all(b"\n")?;
    }

    let mut bytes = Vec::new();
    let mut chunk = [0; 16 * 1024];
    loop {
        // Poll against one absolute deadline rather than a fresh timeout per
        // chunk. A peer that trickles bytes cannot hold this worker forever.
        let timeout = Timespec::try_from(remaining(until)?)?;
        let mut fds = [PollFd::new(&stream, PollFlags::IN)];
        ensure!(poll(&mut fds, Some(&timeout))? != 0, "Supervisor timeout");
        let n = stream
            .read(&mut chunk)
            .context("Receiving supervisor response")?;
        ensure!(n > 0, "Incomplete supervisor response");
        let line = &chunk[..n];
        let newline = line.iter().position(|b| *b == b'\n');
        let data = &line[..newline.unwrap_or(n)];
        ensure!(
            bytes.len() + data.len() <= MAX_SNAPSHOT,
            "Supervisor response exceeds 8 MiB"
        );
        bytes.extend_from_slice(data);
        if newline.is_some() {
            ensure!(data.len() + 1 == n, "Unexpected trailing response");
            break;
        }
    }
    let mut snapshot: Snapshot =
        serde_json::from_slice(&bytes).context("Invalid supervisor response")?;
    sanitize(&mut snapshot);
    Ok(snapshot)
}

fn clean_job(job: &mut Job) {
    for s in [
        &mut job.repo,
        &mut job.name,
        &mut job.workflow,
        &mut job.git_ref,
        &mut job.commit,
    ] {
        *s = display_text(s, 192);
    }
}

/// Treat job names, refs, step titles, hardware labels and status messages as
/// untrusted display data even when the supervisor itself is authenticated.
fn sanitize(snapshot: &mut Snapshot) {
    let host = &mut snapshot.system;
    for s in [
        &mut snapshot.target,
        &mut snapshot.limit_reason,
        &mut snapshot.boot_id,
        &mut host.model,
        &mut host.interface,
        &mut host.address,
        &mut host.gateway,
    ]
    .into_iter()
    .chain(&mut snapshot.tools)
    .chain(&mut snapshot.labels)
    {
        *s = display_text(s, 192);
    }
    snapshot.message = display_text(&snapshot.message, 512);
    for worker in &mut snapshot.workers {
        worker.runner_name = display_text(&worker.runner_name, 192);
        worker.note = display_text(&worker.note, 512);
        if let Some(job) = &mut worker.job {
            clean_job(job);
        }
    }
    for run in &mut snapshot.runs {
        run.boot_id = display_text(&run.boot_id, 192);
        clean_job(&mut run.job);
        for step in &mut run.steps {
            step.name = display_text(&step.name, 192);
        }
    }
}

#[cfg(test)]
mod tests;
