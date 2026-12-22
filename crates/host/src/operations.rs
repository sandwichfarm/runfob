//! Adapters for the privileged slot helper and unprivileged GitHub broker.
//! No process arguments, log lines or inherited environment contain credentials.
use crate::fleet::{Action, Event, Reply, Request};
use crate::history::Reading;
use anyhow::{Context, Result, ensure};
use nix::fcntl::{FcntlArg, OFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use runfob_broker::Broker;
use runfob_core::{Job, Secret};
use runfob_github::{JobReport, Registration, Result as GitHubResult, Runner};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const HELPER: &str = "/usr/lib/runfob/slot";
const OUTPUT_LIMIT: usize = 128 * 1024;

fn nonblocking(fd: &impl AsFd) -> Result<()> {
    let flags = OFlag::from_bits_truncate(fcntl(fd, FcntlArg::F_GETFL)?);
    fcntl(fd, FcntlArg::F_SETFL(flags | OFlag::O_NONBLOCK))?;
    Ok(())
}

fn ready<T>(result: io::Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// Observe the exit without reaping. Keeping the leader's PID reserved until
// killpg prevents signalling a newly created, unrelated process group.
fn exited(pid: Pid) -> Result<bool> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: waitid receives a valid output buffer and an owned child PID.
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            pid.as_raw() as _,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    nix::errno::Errno::result(result)?;
    // SAFETY: waitid succeeded. A non-ready child leaves si_signo at zero.
    Ok(unsafe { info.assume_init() }.si_signo == libc::SIGCHLD)
}

fn transfer(
    child: &mut Child,
    group: Pid,
    secret: Option<Secret>,
    deadline: Instant,
) -> Result<Zeroizing<Vec<u8>>> {
    let mut reader = child.stdout.take().context("Missing slot output")?;
    nonblocking(&reader)?;
    let mut writer = if let Some(value) = secret {
        let pipe = child.stdin.take().context("Missing registration pipe")?;
        nonblocking(&pipe)?;
        Some((pipe, value, 0usize))
    } else {
        None
    };
    let mut bytes = Zeroizing::new(Vec::new());
    let mut buffer = Zeroizing::new([0u8; 8192]);
    let mut eof = false;
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .context("Worker operation timed out")?;
        let done = exited(group)?;
        // Drain every buffered byte before inspecting the final child status.
        // A descendant can inherit the pipes, so EOF alone cannot signal exit.
        while !eof {
            let Some(n) = ready(reader.read(&mut buffer[..]))? else {
                break;
            };
            ensure!(bytes.len() + n <= OUTPUT_LIMIT, "Worker response too large");
            bytes.extend_from_slice(&buffer[..n]);
            eof = n == 0;
        }
        if done {
            ensure!(writer.is_none(), "Registration handoff failed");
            // The leader cannot send another byte. Waiting for EOF here can
            // instead wait on an unrelated concurrent fork or a grandchild.
            return Ok(bytes);
        }
        if let Some((pipe, value, offset)) = &mut writer {
            let payload = value.expose().as_bytes();
            if let Some(n) = ready(pipe.write(&payload[*offset..]))? {
                *offset += n;
                if *offset == payload.len() {
                    // EOF tells the helper the complete registration is ready.
                    writer = None;
                }
            }
        }
        let mut fds = Vec::with_capacity(2);
        if !eof {
            fds.push(PollFd::new(reader.as_fd(), PollFlags::POLLIN));
        }
        if let Some((pipe, ..)) = &writer {
            fds.push(PollFd::new(pipe.as_fd(), PollFlags::POLLOUT));
        }
        // Bound child-exit latency even after the helper closes both pipes.
        poll(&mut fds, left.as_millis().clamp(1, 25) as u16)?;
    }
}

fn invoke(
    helper: &str,
    command: &str,
    slots: &[u8],
    secret: Option<Secret>,
    timeout: Duration,
) -> Result<Zeroizing<Vec<u8>>> {
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(helper)
        .arg(command)
        .args(slots.iter().map(u8::to_string))
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("LC_ALL", "C.UTF-8")
        .current_dir("/")
        .process_group(0)
        .stdin(if secret.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let group = Pid::from_raw(child.id() as i32);
    let response = transfer(&mut child, group, secret, deadline);
    // Always clean up before reaping, including oversized output, broken
    // handoff, timeout and a helper that returned with grandchildren.
    let _ = killpg(group, Signal::SIGKILL);
    let status = child.wait()?;
    let bytes = response?;
    ensure!(status.success(), "Worker operation failed");
    Ok(bytes)
}

// Bind the serial actor to a fixed set of operations at compile time. Only
// the isolated broker implements this interface in a production build.
pub(crate) trait Endpoint: Send + Sized + 'static {
    const METHODS: Methods<Self>;
}

pub(crate) struct Methods<B> {
    register: fn(&mut B, &str, &[String]) -> GitHubResult<Registration>,
    inspect: fn(&mut B, u64) -> GitHubResult<Option<Runner>>,
    find: fn(&mut B, &str) -> GitHubResult<Option<Runner>>,
    retire: fn(&mut B, u64, &str) -> GitHubResult<()>,
    report: fn(&mut B, &Job, u64, &str) -> GitHubResult<Option<JobReport>>,
}

impl Endpoint for Broker {
    const METHODS: Methods<Self> = Methods {
        register: Self::create,
        inspect: Self::status,
        find: Self::find,
        retire: Self::remove_idle,
        report: Self::job,
    };
}

fn github<B: Endpoint>(broker: &mut B, request: Request) -> Reply {
    let api = B::METHODS;
    match request {
        Request::Register(n, name, labels) => {
            Reply::Registered(n, (api.register)(broker, &name, &labels))
        }
        Request::Inspect(n, id) => Reply::Inspected(n, (api.inspect)(broker, id)),
        Request::Find(n, name) => Reply::Found(n, (api.find)(broker, &name)),
        Request::Retire(n, id, name) => Reply::Retired(n, (api.retire)(broker, id, &name)),
        Request::Report(id, name, job) => Reply::Report(id, (api.report)(broker, &job, id, &name)),
    }
}

pub(crate) struct Operations {
    api: Sender<Request>,
    local: Sender<Event>,
    pub events: Receiver<Event>,
}

impl Operations {
    pub fn start<B: Endpoint>(mut broker: B) -> Result<Self> {
        let (api, requests) = mpsc::channel();
        let (local, events) = mpsc::channel();
        let results = local.clone();
        let process = move || {
            let _ = requests.into_iter().try_for_each(|request| {
                let reply = github(&mut broker, request);
                results.send(Event::Api(reply)).ok()
            });
        };
        thread::Builder::new()
            .name("github".into())
            .spawn(process)?;
        Ok(Self { api, local, events })
    }

    pub fn submit(&self, action: Action) -> Result<()> {
        self.dispatch(HELPER, action)
    }

    fn schedule(&self, task: impl FnOnce() -> Event + Send + 'static) -> Result<()> {
        let results = self.local.clone();
        let process = move || {
            let _ = results.send(task());
        };
        thread::Builder::new().name("slot".into()).spawn(process)?;
        Ok(())
    }

    fn dispatch(&self, helper: &str, action: Action) -> Result<()> {
        let helper = helper.to_owned();
        let run = move |cmd, slots: &[u8], value, secs| {
            invoke(&helper, cmd, slots, value, Duration::from_secs(secs))
        };
        match action {
            Action::Api(request) => self.api.send(request).context("Broker unavailable"),
            Action::Prepare(n) => {
                self.schedule(move || Event::Prepared(n, run("prepare", &[n], None, 120).is_ok()))
            }
            Action::Launch(n, secret) => self.schedule(move || {
                Event::Launched(n, run("launch", &[n], Some(secret), 45).is_ok())
            }),
            Action::Cleanup(n) => {
                self.schedule(move || Event::Cleaned(n, run("cleanup", &[n], None, 120).is_ok()))
            }
            Action::Poll(ids) => self.schedule(move || {
                let readings = run("poll", &ids, None, 20)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<BTreeMap<u8, Reading>>(&b).ok())
                    .unwrap_or_default();
                Event::Polled(ids, readings)
            }),
        }
    }
}

#[cfg(test)]
mod tests;
