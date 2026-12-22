//! Private host-to-broker IPC for the live Linux image.
//!
//! The host launches its own executable with the internal `__broker` argument,
//! then sends the credential over an unnamed socket after privilege drop. Keep
//! the calling thread alive while the broker is in use. Linux ties the parent
//! death signal to the thread that created the child.
#![cfg(unix)]
mod frame;
mod process;

use anyhow::{Context, Result, ensure};
use runfob_core::{Credential, Job, Scope};
use runfob_github::{Client, Result as GitHubResult};
pub use runfob_github::{Error, JobReport, Registration, Runner};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const STARTUP: Duration = Duration::from_secs(10);
const CALL: Duration = Duration::from_secs(45);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
enum Request {
    Check,
    Create {
        name: String,
        labels: Vec<String>,
    },
    Status {
        id: u64,
    },
    Find {
        name: String,
    },
    RemoveIdle {
        id: u64,
        name: String,
    },
    Job {
        hint: Job,
        runner_id: u64,
        runner_name: String,
    },
}

impl Request {
    // A disconnected create may already have registered a worker. The caller
    // must reconcile its unique name before considering another registration.
    fn interrupted(&self) -> Error {
        match self {
            Self::Create { .. } => Error::Uncertain,
            _ => Error::BrokerStopped,
        }
    }
}

/// Serial access to GitHub. Holds the child handle and socket, never the
/// credential itself. A framing failure invalidates the process and channel.
pub struct Broker {
    child: Option<Child>,
    socket: UnixStream,
    timeout: Duration,
}

impl Broker {
    pub fn start(scope: &Scope, credential: &Credential) -> Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg("__broker");
        Self::launch(command, process::Identity::dedicated()?, scope, credential)
    }

    fn launch(
        command: Command,
        identity: process::Identity,
        scope: &Scope,
        credential: &Credential,
    ) -> Result<Self> {
        scope.validate()?;
        credential.validate()?;
        let (child, socket) = process::spawn(command, identity)?;
        let broker = Self {
            child: Some(child),
            socket,
            timeout: CALL,
        };
        let end = Instant::now() + STARTUP;
        let ready: bool =
            frame::read(&broker.socket, Some(end))?.context("Broker closed before startup")?;
        ensure!(ready, "Broker refused startup");
        frame::write(&broker.socket, &(scope, credential), end)?;
        let reply: GitHubResult<()> =
            frame::read(&broker.socket, Some(end))?.context("Broker closed during startup")?;
        reply?;
        Ok(broker)
    }

    fn call<T: DeserializeOwned>(&mut self, req: Request) -> GitHubResult<T> {
        if self.child.is_none() {
            return Err(Error::BrokerStopped);
        }
        let end = Instant::now() + self.timeout;
        let response = frame::write(&self.socket, &req, end)
            .and_then(|_| frame::read::<GitHubResult<T>>(&self.socket, Some(end)));
        if let Ok(Some(outcome)) = response {
            return outcome;
        }
        // Never allow a late response to be interpreted as the next reply.
        self.stop();
        Err(req.interrupted())
    }

    pub fn check_access(&mut self) -> GitHubResult<()> {
        self.call(Request::Check)
    }

    pub fn create(&mut self, name: &str, labels: &[String]) -> GitHubResult<Registration> {
        self.call(Request::Create {
            name: name.to_owned(),
            labels: labels.to_vec(),
        })
    }

    pub fn status(&mut self, id: u64) -> GitHubResult<Option<Runner>> {
        self.call(Request::Status { id })
    }

    pub fn find(&mut self, name: &str) -> GitHubResult<Option<Runner>> {
        self.call(Request::Find {
            name: name.to_owned(),
        })
    }

    pub fn remove_idle(&mut self, id: u64, name: &str) -> GitHubResult<()> {
        self.call(Request::RemoveIdle {
            id,
            name: name.to_owned(),
        })
    }

    pub fn job(
        &mut self,
        hint: &Job,
        runner_id: u64,
        runner_name: &str,
    ) -> GitHubResult<Option<JobReport>> {
        self.call(Request::Job {
            hint: hint.clone(),
            runner_id,
            runner_name: runner_name.to_owned(),
        })
    }

    fn stop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Call only in the dedicated `__broker` subprocess. There is no listener or
/// externally configurable endpoint.
pub fn serve() -> Result<()> {
    serve_client(&process::authenticated()?)
}

fn serve_client(socket: &UnixStream) -> Result<()> {
    let end = Instant::now() + STARTUP;
    frame::write(socket, &true, end)?;
    let (scope, credential): (Scope, Credential) =
        frame::read(socket, Some(end))?.context("Missing broker initialization")?;
    let mut client = Client::new(&scope, &credential);
    drop(credential);
    frame::write(socket, &client.as_ref().map(|_| ()), end)?;
    let client = client
        .as_mut()
        .map_err(|_| anyhow::anyhow!("Invalid GitHub broker credentials"))?;
    while let Some(request) = frame::read(socket, None)? {
        match request {
            Request::Check => reply(socket, client.check_access())?,
            Request::Create { name, labels } => reply(socket, client.create(&name, &labels))?,
            Request::Status { id } => reply(socket, client.status(id))?,
            Request::Find { name } => reply(socket, client.find(&name))?,
            Request::RemoveIdle { id, name } => reply(socket, client.remove_idle(id, &name))?,
            Request::Job {
                hint,
                runner_id,
                runner_name,
            } => reply(socket, client.job(&hint, runner_id, &runner_name))?,
        }
    }
    Ok(())
}

fn reply<T: Serialize>(socket: &UnixStream, response: GitHubResult<T>) -> Result<()> {
    frame::write(socket, &response, Instant::now() + STARTUP)
}

#[cfg(test)]
mod tests;
