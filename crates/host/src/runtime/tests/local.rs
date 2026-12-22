//! Test-only substitutes for the Linux boot environment. Keep the actual
//! encrypted vault, signed manifest, session, worker state and IPC messages.
use crate::{
    fleet::{Action, Event},
    ipc,
};
use anyhow::{Context, Result, ensure};
use runfob_core::{BootMode, Credential, Delivery, Scope, Secret, System, Wifi};
use runfob_release::Release;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::File;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::time::Duration;
use tempfile::NamedTempFile;

pub(crate) const SYSTEMCTL: &str = "/usr/bin/true";

#[derive(Default)]
pub(crate) struct Scenario {
    pub disk: Option<BootDisk>,
    pub answers: VecDeque<Secret>,
    pub events: Vec<String>,
    pub delays: Vec<Duration>,
    pub layouts: Vec<String>,
    pub applied: Vec<String>,
    pub unavailable: Vec<String>,
    pub controls: Option<Receiver<ipc::Request>>,
    pub fail_broker: bool,
    pub terminate: bool,
}

thread_local! {
    static SCRIPT: RefCell<Scenario> = RefCell::default();
}

pub(crate) fn script<T>(apply: impl FnOnce(&mut Scenario) -> T) -> T {
    SCRIPT.with_borrow_mut(apply)
}

pub(crate) fn prompt(layout: &mut String) -> Result<Secret> {
    script(|s| {
        s.layouts.push(layout.clone());
        *layout = "de".into();
        s.answers.pop_front().context("missing input")
    })
}

pub(crate) fn set_layout(layout: &str) -> bool {
    script(|s| {
        s.applied.push(layout.to_owned());
        !s.unavailable.iter().any(|name| name == layout)
    })
}

pub(crate) fn marker(msg: &str) {
    script(|s| s.events.push(msg.to_owned()));
}

pub(crate) fn message(msg: &str) {
    marker(msg);
}

pub(crate) fn sleep(delay: Duration) {
    if delay < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(2));
    }
    script(|s| s.delays.push(delay));
}

pub(crate) fn network(wifi: Option<&Wifi>) -> Result<()> {
    ensure!(
        wifi.is_some_and(|w| w.ssid == "available"),
        "network unavailable"
    );
    Ok(())
}

pub(crate) fn listen() -> Result<Receiver<ipc::Request>> {
    script(|s| s.controls.take().context("missing listener"))
}

#[derive(Default)]
pub(crate) struct Monitor {
    pub system: Option<System>,
    pub samples: usize,
}

impl Monitor {
    pub fn sample(&mut self) -> Result<System> {
        self.samples += 1;
        if script(|s| std::mem::take(&mut s.terminate)) {
            // The one signal test runs in a separate test process.
            signal_hook::low_level::raise(signal_hook::consts::SIGTERM)?;
        }
        self.system.clone().context("metrics unavailable")
    }
}

pub(crate) struct Broker;
impl Broker {
    pub fn start(scope: &Scope, credentials: &Credential) -> Result<Self> {
        scope.validate()?;
        credentials.validate()?;
        ensure!(!script(|s| s.fail_broker), "broker unavailable");
        Ok(Self)
    }
}

pub(crate) struct Operations {
    pub send: Sender<Event>,
    pub events: Receiver<Event>,
    pub submitted: RefCell<Vec<Action>>,
    pub failed: Cell<bool>,
}

impl Operations {
    pub fn start(_: Broker) -> Result<Self> {
        let (send, events) = mpsc::channel();
        Ok(Self {
            send,
            events,
            submitted: RefCell::default(),
            failed: Cell::new(false),
        })
    }

    pub fn submit(&self, action: Action) -> Result<()> {
        ensure!(!self.failed.get(), "slot channel closed");
        self.submitted.borrow_mut().push(action);
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct BootDisk {
    pub mode: BootMode,
    pub release: Release,
    pub media: Arc<NamedTempFile>,
    pub present: Arc<AtomicBool>,
    pub mounts: Arc<Mutex<Vec<BootMode>>>,
    pub results: Arc<Mutex<VecDeque<Result<()>>>>,
}

impl BootDisk {
    pub fn new(mode: BootMode) -> Self {
        Self {
            mode,
            release: runfob_release::fixtures::release(b"test components"),
            media: Arc::new(NamedTempFile::new().unwrap()),
            present: Arc::new(AtomicBool::new(true)),
            mounts: Arc::default(),
            results: Arc::default(),
        }
    }

    pub fn open() -> Result<Self> {
        script(|s| s.disk.take().context("missing drive"))
    }

    pub fn present(&self) -> bool {
        self.present.load(Ordering::Acquire)
    }

    pub fn vault(&self, write: bool) -> Result<File> {
        ensure!(self.present(), "drive missing");
        Ok(File::options()
            .read(true)
            .write(write)
            .open(self.media.path())?)
    }

    pub fn mount(
        &self,
        tools: &[String],
        delivery: Delivery,
        token: Option<&Secret>,
        mut progress: impl FnMut(&str),
    ) -> Result<()> {
        assert_eq!(tools, ["node", "python"]);
        assert_eq!(token.is_some(), delivery == Delivery::Download);
        self.mounts.lock().unwrap().push(self.mode);
        progress("Checking worker");
        self.results.lock().unwrap().pop_front().unwrap_or(Ok(()))
    }
}
