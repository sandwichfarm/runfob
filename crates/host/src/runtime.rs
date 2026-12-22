//! Root supervisor. Keep unlock input, profile data and one-use registration
//! channels separate from the local console.
use crate::{fleet::Fleet, ipc, operations::Operations};
use anyhow::{Context, Result, ensure};
use runfob_boot::{marker, message, prompt};
use runfob_broker::Broker;
use runfob_bundles::{BootDisk, MountError};
use runfob_core::{BootMode, Control, Delivery, Profile, Scope, Secret, Snapshot};
use runfob_release::Release;
use runfob_telemetry::Monitor;
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Sender},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn unlock(disk: &BootDisk) -> Result<Profile> {
    let mut layout = "us".to_string();
    loop {
        let mut file = disk.vault(false)?;
        let pass = prompt(&mut layout)?;
        let opened = runfob_vault::unlock(&mut file, &pass);
        drop(pass);
        if let Ok(profile) = opened {
            marker("unlocked");
            if profile.generation > 1 {
                marker("saved defaults loaded");
            }
            return Ok(profile);
        }
        marker("unlock failed");
        message("Wrong passphrase or damaged profile. Check the keyboard layout and try again.");
        thread::sleep(Duration::from_secs(2));
    }
}

fn initial_view(profile: &Profile, mode: BootMode, release: &Release) -> Result<Snapshot> {
    let mut labels: Vec<_> = ["self-hosted", "linux", "x64"].map(str::to_string).into();
    for id in std::iter::once("worker").chain(profile.tools.iter().map(String::as_str)) {
        labels.push(release.component(id)?.label.clone());
    }
    for custom in &profile.labels {
        if !labels
            .iter()
            .any(|label| label.eq_ignore_ascii_case(custom))
        {
            labels.push(custom.clone());
        }
    }
    let target = match &profile.scope {
        Scope::Repository { owner, repo } => format!("{owner}/{repo}"),
        Scope::Organization { org, group_id } => format!("{org} · group {group_id}"),
    };
    Ok(Snapshot {
        boot_id: uuid::Uuid::new_v4().simple().to_string(),
        mode,
        target,
        settings: profile.settings.clone(),
        tools: profile.tools.clone(),
        labels,
        runs: if profile.settings.keep_history {
            profile.history.clone()
        } else {
            vec![]
        },
        message: "Checking the boot drive…".into(),
        ..Snapshot::default()
    })
}

struct Save {
    profile_id: String,
    generation: u64,
    session: Snapshot,
    pass: Secret,
}

impl Save {
    fn write(self, file: &mut std::fs::File) -> Result<u64> {
        // Re-open the authenticated profile on demand. A worker boot never
        // needs to retain the passphrase or a second copy of the App key.
        let mut current = runfob_vault::unlock(file, &self.pass)?;
        ensure!(
            current.id == self.profile_id && current.generation == self.generation,
            "Profile changed"
        );
        current.settings = self.session.settings;
        current.history = if current.settings.keep_history {
            self.session.runs
        } else {
            vec![]
        };
        runfob_vault::save(file, &current, &self.pass)
    }
}

enum Update {
    WifiFailed,
    Progress(String),
    Mounted(BootMode),
    MountFailed(MountError),
    Saved(Option<u64>),
}

struct Session {
    id: String,
    generation: u64,
    disk: BootDisk,
    delivery: Delivery,
    download_token: Option<Secret>,
    fleet: Fleet,
    saving: bool,
    mounting: bool,
    mounted: bool,
    lost: bool,
    linked: Option<bool>,
    check_after: u64,
    connection_tries: u32,
    console_ready: bool,
}

impl Session {
    fn connect(
        profile: Profile,
        disk: BootDisk,
        updates: Sender<Update>,
    ) -> Result<(Self, Operations)> {
        let view = initial_view(&profile, disk.mode, &disk.release)?;
        let broker = Broker::start(&profile.scope, &profile.credential)?;
        drop(profile.credential);
        let operations = Operations::start(broker)?;
        if let Some(wifi) = profile.wifi {
            thread::Builder::new().name("wifi".into()).spawn(move || {
                if runfob_boot::network(Some(&wifi)).is_err() {
                    let _ = updates.send(Update::WifiFailed);
                }
            })?;
        }
        Ok((
            Self {
                id: profile.id,
                generation: profile.generation,
                disk,
                delivery: profile.delivery,
                download_token: profile.download_token,
                fleet: Fleet::new(view),
                saving: false,
                mounting: false,
                mounted: false,
                lost: false,
                linked: None,
                check_after: 0,
                connection_tries: 0,
                console_ready: false,
            },
            operations,
        ))
    }

    fn mount(&mut self, updates: Sender<Update>) -> Result<()> {
        self.mounting = true;
        let mut disk = self.disk.clone();
        let tools = self.fleet.view.tools.clone();
        let delivery = self.delivery;
        let token = self.download_token.clone();
        thread::Builder::new()
            .name("bundles".into())
            .spawn(move || {
                let progress = |id: &str| {
                    let _ = updates.send(Update::Progress(format!("Verifying {id}…")));
                };
                let mut result = disk.mount(&tools, delivery, token.as_ref(), progress);
                if matches!(
                    result
                        .as_ref()
                        .err()
                        .and_then(|e| e.downcast_ref::<MountError>()),
                    Some(MountError::Memory)
                ) && disk.mode == BootMode::Ram
                    && delivery == Delivery::Preload
                {
                    marker("RAM short, using USB for bundles");
                    disk.mode = BootMode::Usb;
                    result = disk.mount(&tools, delivery, None, progress);
                }
                let update = match result {
                    Ok(()) => Update::Mounted(disk.mode),
                    Err(e) => Update::MountFailed(
                        e.downcast::<MountError>().unwrap_or(MountError::Invalid),
                    ),
                };
                let _ = updates.send(update);
            })?;
        Ok(())
    }

    fn poll_host(
        &mut self,
        monitor: &mut Monitor,
        updates: &Sender<Update>,
        now: u64,
    ) -> Result<()> {
        if !self.fleet.view.detached && !self.disk.present() && !self.lost {
            self.lost = true;
            marker("media lost");
            self.fleet.view.message = "USB removed unexpectedly. Powering off".into();
            self.fleet.control(Control::Shutdown { force: true });
        }
        if self.lost {
            return Ok(());
        }
        match monitor.sample() {
            Ok(system) => {
                let linked = !system.address.is_empty() && !system.gateway.is_empty();
                if self.linked != Some(linked) {
                    self.linked = Some(linked);
                    if !linked {
                        marker("waiting for network");
                        self.fleet.view.online = false;
                        self.fleet.view.message =
                            "Waiting for network. Check Ethernet or Wi-Fi".into();
                    } else {
                        marker("network ready");
                        self.fleet.view.message = "Checking GitHub access…".into();
                    }
                }
                self.fleet.measure(system);
            }
            Err(_) => {
                self.linked = None;
                self.fleet.disconnected();
                self.fleet.view.message =
                    "Host measurements unavailable. New jobs are on hold".into();
            }
        }
        if std::mem::take(&mut self.fleet.retry) {
            self.check_after = 0;
            self.connection_tries = 0;
        }
        if !self.fleet.view.stopping
            && !self.mounting
            && !self.mounted
            && now >= self.check_after
            && (self.delivery == Delivery::Preload || self.linked == Some(true))
        {
            self.mount(updates.clone())?;
        }
        Ok(())
    }

    fn update(&mut self, update: Update, now: u64) {
        let label = match update {
            Update::Progress(label) => label,
            Update::WifiFailed => {
                "Could not connect to saved Wi-Fi. Connect Ethernet or check the profile".into()
            }
            Update::Saved(saved) => {
                self.saving = false;
                match saved {
                    Some(generation)=>{
                        self.generation=generation;
                        marker("defaults saved");
                        "Defaults saved to the encrypted profile".into()
                    }
                    None=>"Save failed. Check the passphrase and drive. Session settings are still active".into()
                }
            }
            Update::Mounted(mode) => {
                self.mounting = false;
                self.mounted = true;
                self.download_token = None;
                self.fleet.view.mode = mode;
                self.fleet.mounted();
                marker("bundles ready");
                if mode == BootMode::Ram {
                    self.fleet.view.detached = true;
                    marker("safe to remove");
                }
                if self.disk.mode != mode {
                    "Not enough memory for toolkits. Keep USB attached".into()
                } else if self.linked == Some(false) {
                    "Waiting for network. Check Ethernet or Wi-Fi".into()
                } else {
                    String::new()
                }
            }
            Update::MountFailed(e) => {
                self.mounting = false;
                self.connection_tries = (self.connection_tries + 1).min(6);
                self.check_after = if matches!(e, MountError::Network) {
                    now + ((1_u64 << self.connection_tries) * 2000).min(120_000)
                } else {
                    u64::MAX
                };
                marker("bundles unavailable");
                e.to_string()
            }
        };
        self.fleet.view.message = label;
    }

    fn control(&mut self, input: ipc::Request, updates: Sender<Update>) -> Result<()> {
        let ipc::Request {
            command,
            pass,
            reply,
        } = input;
        let pause = matches!(command, Control::Pause { paused: true });
        if command == Control::Save {
            if self.saving
                || self.fleet.view.stopping
                || self.fleet.view.detached
                || self.disk.mode == BootMode::Ram && !self.mounted
            {
                self.fleet.view.message =
                    "Cannot save now. Keep the USB attached in USB mode".into();
            } else if let Some(pass) = pass {
                self.saving = true;
                self.fleet.view.message = "Saving to USB…".into();
                let save = Save {
                    profile_id: self.id.clone(),
                    generation: self.generation,
                    session: self.fleet.snapshot(),
                    pass,
                };
                let disk = self.disk.clone();
                thread::Builder::new().name("save".into()).spawn(move || {
                    let generation = disk
                        .vault(true)
                        .and_then(|mut file| save.write(&mut file))
                        .ok();
                    let _ = updates.send(Update::Saved(generation));
                })?;
            }
        } else {
            self.fleet.control(command);
        }
        if pause && self.fleet.view.paused {
            marker("paused");
        }
        if reply.send(self.fleet.snapshot()).is_ok() && !self.console_ready {
            self.console_ready = true;
            marker("console ready");
        }
        Ok(())
    }
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("/usr/bin/systemctl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    ensure!(status.success(), "Could not control the local service");
    Ok(())
}

pub fn run() -> Result<()> {
    let disk = BootDisk::open().inspect_err(|_| {
        marker("invalid manifest");
        message("Could not verify the runfob system. Prepare the USB again on a trusted computer.");
    })?;
    let profile = unlock(&disk)?;
    let (updates, changes) = mpsc::channel();
    let (mut session, operations) =
        Session::connect(profile, disk, updates.clone()).inspect_err(|_| {
            marker("service failed");
            message("Unable to start the GitHub service. Check the profile and restart.");
        })?;
    let controls = ipc::start()?;
    systemctl(&["start", "--no-block", "runfob-console.service"])?;
    let terminating = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, terminating.clone())?;
    let mut monitor = Monitor::default();
    let start = Instant::now();
    let mut sample_at = 0;
    let mut stop_after = None;
    loop {
        let now = start.elapsed().as_millis() as u64;
        if terminating.load(Ordering::Acquire) {
            session.fleet.control(Control::Shutdown { force: true });
        }
        for change in changes.try_iter() {
            session.update(change, now);
        }
        if now >= sample_at {
            sample_at = now + 1000;
            session.poll_host(&mut monitor, &updates, now)?;
        }
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        for event in operations.events.try_iter() {
            if let Some(next) = session.fleet.event(event, now, wall) {
                operations.submit(next)?;
            }
        }
        for notice in session.fleet.notices.drain(..) {
            marker(&notice);
        }
        for action in session.fleet.tick(now) {
            operations.submit(action)?;
        }
        if session.fleet.view.stopping {
            let force_timeout =
                session.fleet.forced && now >= *stop_after.get_or_insert(now + 20_000);
            if (session.fleet.empty() && !session.saving) || force_timeout {
                marker("stopped");
                if !terminating.load(Ordering::Acquire) {
                    systemctl(&["poweroff", "--no-block"])?;
                }
                return Ok(());
            }
        }
        match controls.recv_timeout(Duration::from_millis(100)) {
            Ok(control) => session.control(control, updates.clone())?,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(anyhow::anyhow!("Console socket closed")).context("Supervisor stopped");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}
