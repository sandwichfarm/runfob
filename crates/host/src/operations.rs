//! Adapters for the privileged slot helper and unprivileged GitHub broker.
//! No process arguments, log lines or inherited environment contain credentials.
use crate::fleet::{Action, Event, Reply, Request};
use crate::history::Reading;
use anyhow::{Context, Result, ensure};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use runfob_broker::Broker;
use runfob_core::Secret;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const HELPER: &str = "/usr/lib/runfob/slot";
const OUTPUT_LIMIT: u64 = 128 * 1024;

fn invoke(
    helper: &str,
    command: &str,
    slots: &[u8],
    secret: Option<Secret>,
    timeout: Duration,
) -> Result<Vec<u8>> {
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
    let output = child.stdout.take().context("Missing slot output")?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        output
            .take(OUTPUT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let writer = secret.map(|value| {
        let sink = child.stdin.take();
        thread::spawn(move || {
            sink.is_some_and(|mut pipe| pipe.write_all(value.expose().as_bytes()).is_ok())
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(result) = child.try_wait()? {
            break result;
        }
        if Instant::now() >= deadline {
            let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
            let _ = child.wait();
            anyhow::bail!("Worker operation timed out");
        }
        thread::sleep(Duration::from_millis(30));
    };
    ensure!(status.success(), "Worker operation failed");
    if let Some(writer) = writer {
        ensure!(
            writer.join().unwrap_or(false),
            "Registration handoff failed"
        );
    }
    let bytes = reader.join().ok().context("Worker output failed")??;
    ensure!(
        bytes.len() as u64 <= OUTPUT_LIMIT,
        "Worker response too large"
    );
    Ok(bytes)
}

fn github(broker: &mut Broker, request: Request) -> Reply {
    match request {
        Request::Register(n, name, labels) => Reply::Registered(n, broker.create(&name, &labels)),
        Request::Inspect(n, id) => Reply::Inspected(n, broker.status(id)),
        Request::Find(n, name) => Reply::Found(n, broker.find(&name)),
        Request::Retire(n, id, name) => Reply::Retired(n, broker.remove_idle(id, &name)),
        Request::Report(id, name, job) => Reply::Report(id, broker.job(&job, id, &name)),
    }
}

fn local(helper: &str, action: Action) -> Event {
    let run = |cmd, slots: &[u8], value, secs| {
        invoke(helper, cmd, slots, value, Duration::from_secs(secs))
    };
    match action {
        Action::Prepare(n) => Event::Prepared(n, run("prepare", &[n], None, 120).is_ok()),
        Action::Launch(n, secret) => {
            Event::Launched(n, run("launch", &[n], Some(secret), 45).is_ok())
        }
        Action::Cleanup(n) => Event::Cleaned(n, run("cleanup", &[n], None, 120).is_ok()),
        Action::Poll(ids) => {
            let readings = run("poll", &ids, None, 20)
                .ok()
                .and_then(|b| serde_json::from_slice::<BTreeMap<u8, Reading>>(&b).ok())
                .unwrap_or_default();
            Event::Polled(ids, readings)
        }
        Action::Api(_) => unreachable!("API requests have a dedicated channel"),
    }
}

pub(crate) struct Operations {
    api: Sender<Request>,
    local: Sender<Event>,
    pub events: Receiver<Event>,
}

impl Operations {
    pub fn start(mut broker: Broker) -> Result<Self> {
        let (api, requests) = mpsc::channel();
        let (local, events) = mpsc::channel();
        let results = local.clone();
        thread::Builder::new()
            .name("github".into())
            .spawn(move || {
                for request in requests {
                    if results
                        .send(Event::Api(github(&mut broker, request)))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { api, local, events })
    }

    pub fn submit(&self, action: Action) -> Result<()> {
        if let Action::Api(request) = action {
            self.api.send(request).context("Broker unavailable")?;
        } else {
            let results = self.local.clone();
            thread::Builder::new().name("slot".into()).spawn(move || {
                let _ = results.send(local(HELPER, action));
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};
    #[test]
    fn bounded_slot_call_and_secret_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("slot");
        fs::write(
            &file,
            r#"#!/bin/sh
set -eu
test "$#" -ge 2
case "$1" in
prepare) test "$2" = 2 ;;
launch) test "$#" = 2 && test "$(cat)" = fixture ;;
poll) printf '%s' '{"2":{"state":"busy","cpu_usec":150000}}' ;;
cleanup) exit 1 ;;
slow) sleep 5 ;;
long) head -c 150000 /dev/zero ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        let h = file.to_str().unwrap();
        assert!(matches!(
            local(h, Action::Prepare(2)),
            Event::Prepared(2, true)
        ));
        assert!(matches!(
            local(h, Action::Cleanup(2)),
            Event::Cleaned(2, false)
        ));
        assert!(matches!(
            local(h, Action::Launch(2, Secret::new("fixture"))),
            Event::Launched(2, true)
        ));
        let Event::Polled(slots, map) = local(h, Action::Poll(vec![2, 3])) else {
            panic!()
        };
        assert_eq!(slots, [2, 3]);
        assert_eq!(map[&2].cpu_usec, Some(150000));
        assert!(invoke(h, "slow", &[2], None, Duration::ZERO).is_err());
        assert!(invoke(h, "long", &[2], None, Duration::from_secs(3)).is_err());
    }
}
