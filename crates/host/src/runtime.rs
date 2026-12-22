//! Root supervisor. Keep unlock input, profile data and one-use registration
//! channels separate from the local console.
use crate::{fleet::Fleet, ipc};
use anyhow::{Context, Result, ensure};
use runfob_bundles::MountError;
use runfob_core::{BootMode, Control, Delivery, Profile, Run, Scope, Secret, Settings, Snapshot};
use runfob_release::Release;
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Keep the hardware boundary explicit. The test binary uses disposable files
// and in-process channels without opening devices or invoking host services.
#[cfg(not(test))]
use {
    crate::{ipc::start as listen, operations::Operations},
    runfob_boot::{marker, message, network, prompt, set_layout},
    runfob_broker::Broker,
    runfob_bundles::BootDisk,
    runfob_telemetry::Monitor,
    std::thread::sleep,
};
#[cfg(not(test))]
const SYSTEMCTL: &str = "/usr/bin/systemctl";

#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::local::{
    BootDisk, Broker, Monitor, Operations, SYSTEMCTL, listen, marker, message, network, prompt,
    set_layout, sleep,
};

const SERVICE_INTERVAL: Duration = Duration::from_millis(100);
const SAMPLE_PERIOD_MS: u64 = 1000;
const FORCE_GRACE_MS: u64 = 20_000;

fn console_keyboard(used: &str, saved: &str) -> Result<()> {
    if used != saved && !set_layout(saved) {
        // A failed loadkeys call can leave a partially changed keyboard map.
        // Return to the layout the operator just used successfully.
        ensure!(
            set_layout(used),
            "Cannot restore the unlock keyboard layout"
        );
        message(&format!(
            "Saved keyboard unavailable. Keeping the {} layout.",
            used.to_ascii_uppercase()
        ));
        sleep(Duration::from_secs(2));
    }
    Ok(())
}

fn unlock(disk: &BootDisk) -> Result<Profile> {
    let mut layout = "us".to_string();
    loop {
        let pass = prompt(&mut layout)?;
        // Reconfirm the physical device after the user finishes typing.
        // Never hold a vault handle while waiting for input or between attempts.
        let mut file = disk.vault(false).inspect_err(|_| {
            marker("media lost");
            message("Cannot open the profile. Check the USB connection and restart.");
        })?;
        let opened = runfob_vault::unlock(&mut file, &pass);
        drop(file);
        drop(pass);
        if let Ok(profile) = opened {
            console_keyboard(&layout, &profile.keyboard)?;
            marker("unlocked");
            if profile.generation > 1 {
                marker("saved defaults loaded");
            }
            return Ok(profile);
        }
        marker("unlock failed");
        message("Wrong passphrase or damaged profile. Check the keyboard layout and try again.");
        sleep(Duration::from_secs(2));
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
    settings: Settings,
    runs: Vec<Run>,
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
        current.settings = self.settings;
        current.history = self.runs;
        runfob_vault::save(file, &current, &self.pass)
    }
}

enum Update {
    WifiFailed,
    UsingUsb,
    Progress(String),
    Mounted(BootMode),
    MountFailed(MountError),
    Saved(Option<u64>),
}

// Failure to allocate a background thread should be handled like failure of
// the operation itself. A settings save must never terminate running jobs.
fn check_task(
    started: std::io::Result<thread::JoinHandle<()>>,
    updates: &Sender<Update>,
    failed: Update,
) -> Result<()> {
    if started.is_err() {
        updates.send(failed).context("Supervisor stopped")?;
    }
    Ok(())
}

struct Session {
    id: String,
    generation: u64,
    disk: BootDisk,
    delivery: Delivery,
    download_token: Option<Secret>,
    fleet: Fleet,
    saving: Option<Settings>,
    updates: Sender<Update>,
    changes: Receiver<Update>,
    next_sample: u64,
    force_deadline: Option<u64>,
    mounting: bool,
    mounted: bool,
    lost: bool,
    linked: Option<bool>,
    check_after: u64,
    connection_tries: u32,
    console_ready: bool,
}

impl Session {
    fn connect(profile: Profile, disk: BootDisk) -> Result<(Self, Operations)> {
        let (updates, changes) = mpsc::channel();
        let view = initial_view(&profile, disk.mode, &disk.release)?;
        let broker = Broker::start(&profile.scope, &profile.credential)?;
        drop(profile.credential);
        let operations = Operations::start(broker)?;
        if let Some(wifi) = profile.wifi {
            let reply = updates.clone();
            let connect_wifi = move || {
                if network(Some(&wifi)).is_err() {
                    let _ = reply.send(Update::WifiFailed);
                }
            };
            let started = thread::Builder::new()
                .name("wifi".into())
                .spawn(connect_wifi);
            check_task(started, &updates, Update::WifiFailed)?;
        }
        Ok((
            Self {
                id: profile.id,
                generation: profile.generation,
                disk,
                delivery: profile.delivery,
                download_token: profile.download_token,
                fleet: Fleet::new(view),
                saving: None,
                updates,
                changes,
                next_sample: 0,
                force_deadline: None,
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

    fn mount(&mut self) -> Result<()> {
        let updates = self.updates.clone();
        let mut disk = self.disk.clone();
        let tools = self.fleet.view.tools.clone();
        let delivery = self.delivery;
        let token = self.download_token.clone();
        let verify_bundles = move || {
            let progress = |label: &str| {
                let _ = updates.send(Update::Progress(label.to_owned()));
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
                let _ = updates.send(Update::UsingUsb);
                disk.mode = BootMode::Usb;
                result = disk.mount(&tools, delivery, None, progress);
            }
            let update = match result {
                Ok(()) => Update::Mounted(disk.mode),
                Err(e) => {
                    Update::MountFailed(e.downcast::<MountError>().unwrap_or(MountError::Invalid))
                }
            };
            let _ = updates.send(update);
        };
        let started = thread::Builder::new()
            .name("bundles".into())
            .spawn(verify_bundles);
        let failed = Update::MountFailed(MountError::System);
        check_task(started, &self.updates, failed)?;
        self.mounting = true;
        Ok(())
    }

    fn media_lost(&mut self) {
        self.lost = true;
        self.download_token = None;
        self.fleet.disconnected();
        marker("media lost");
        self.fleet.view.message = "USB removed unexpectedly. Powering off".into();
        self.fleet.control(Control::Shutdown { force: true });
    }

    fn poll_host(&mut self, monitor: &mut Monitor, now: u64) -> Result<()> {
        if self.lost {
            return Ok(());
        }
        if !self.fleet.view.detached && !self.disk.present() {
            self.media_lost();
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
            self.mount()?;
        }
        Ok(())
    }

    fn update(&mut self, update: Update, now: u64) {
        // A late download or mount cannot override media loss or announce
        // removal after a stop request. Still wait for an in-flight save.
        if self.fleet.view.stopping && !matches!(update, Update::Saved(_)) {
            return;
        }
        let label = match update {
            Update::Progress(label) => label,
            Update::UsingUsb => {
                marker("RAM short, using USB for bundles");
                "Not enough memory for toolkits. Keep USB attached".into()
            }
            Update::WifiFailed => {
                "Could not connect to saved Wi-Fi. Connect Ethernet or check the profile".into()
            }
            Update::Saved(saved) => {
                let pending = self.saving.take();
                if self.lost {
                    return;
                }
                if let Some(generation) = saved {
                    self.generation = generation;
                    marker("defaults saved");
                    if pending.as_ref() == Some(&self.fleet.view.settings) {
                        "Defaults saved to the encrypted profile".into()
                    } else {
                        "Defaults saved. Newer changes apply to this session only".into()
                    }
                } else {
                    "Save failed. Check the passphrase and drive. Session settings are still active"
                        .into()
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
                } else {
                    match self.linked {
                        Some(false) => "Waiting for network. Check Ethernet or Wi-Fi".into(),
                        Some(true) => String::new(),
                        None => "Host measurements unavailable. New jobs are on hold".into(),
                    }
                }
            }
            Update::MountFailed(e) => {
                self.mounting = false;
                if e == MountError::Media {
                    self.media_lost();
                    return;
                }
                self.connection_tries = (self.connection_tries + 1).min(6);
                self.check_after = if matches!(e, MountError::Network) {
                    now.saturating_add(((1_u64 << self.connection_tries) * 2000).min(120_000))
                } else {
                    u64::MAX
                };
                marker("bundles unavailable");
                e.to_string()
            }
        };
        self.fleet.view.message = label;
    }

    fn control(&mut self, input: ipc::Request) -> Result<()> {
        let ipc::Request {
            command,
            pass,
            reply,
        } = input;
        let pause = matches!(command, Control::Pause { paused: true });
        if command == Control::Save {
            if self.saving.is_some()
                || self.fleet.view.stopping
                || self.fleet.view.detached
                || self.disk.mode == BootMode::Ram && !self.mounted
            {
                self.fleet.view.message =
                    "Cannot save now. Keep the USB attached in USB mode".into();
            } else if let Some(pass) = pass {
                let settings = self.fleet.view.settings.clone();
                let updates = self.updates.clone();
                let save = Save {
                    profile_id: self.id.clone(),
                    generation: self.generation,
                    runs: if settings.keep_history {
                        self.fleet.view.runs.clone()
                    } else {
                        Vec::new()
                    },
                    settings: settings.clone(),
                    pass,
                };
                let disk = self.disk.clone();
                let save_defaults = move || {
                    let generation = disk
                        .vault(true)
                        .and_then(|mut file| save.write(&mut file))
                        .ok();
                    let _ = updates.send(Update::Saved(generation));
                };
                let started = thread::Builder::new()
                    .name("save".into())
                    .spawn(save_defaults);
                check_task(started, &self.updates, Update::Saved(None))?;
                self.saving = Some(settings);
                self.fleet.view.message = "Saving to USB…".into();
            } else {
                self.fleet.view.message = "Enter the boot passphrase to save defaults".into();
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

    fn advance(
        &mut self,
        monitor: &mut Monitor,
        operations: &Operations,
        now: u64,
        wall: u64,
    ) -> Result<()> {
        while let Ok(change) = self.changes.try_recv() {
            self.update(change, now);
        }
        if now >= self.next_sample {
            self.next_sample = now.saturating_add(SAMPLE_PERIOD_MS);
            self.poll_host(monitor, now)?;
        }
        for event in operations.events.try_iter() {
            if let Some(next) = self.fleet.event(event, now, wall) {
                operations.submit(next)?;
            }
        }
        // An older GitHub reply can arrive after the link has gone down.
        if self.linked != Some(true) || self.lost {
            self.fleet.disconnected();
        }
        for notice in self.fleet.notices.drain(..) {
            marker(&notice);
        }
        for action in self.fleet.tick(now) {
            operations.submit(action)?;
        }
        Ok(())
    }

    fn stopped(&mut self, now: u64) -> bool {
        if !self.fleet.view.stopping {
            return false;
        }
        // A graceful drain has no arbitrary job deadline. The grace period
        // starts when a force request arrives, even after a long drain.
        let expired = self.fleet.forced
            && now
                >= *self
                    .force_deadline
                    .get_or_insert(now.saturating_add(FORCE_GRACE_MS));
        (self.fleet.empty() && self.saving.is_none()) || expired
    }

    fn supervise(
        mut self,
        operations: Operations,
        controls: Receiver<ipc::Request>,
        terminating: &AtomicBool,
    ) -> Result<()> {
        let mut monitor = Monitor::default();
        let start = Instant::now();
        let mut fault = None;
        loop {
            let now = start.elapsed().as_millis() as u64;
            if terminating.load(Ordering::Acquire) || fault.is_some() {
                self.fleet.control(Control::Shutdown { force: true });
            }
            let wall = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if let Err(error) = self.advance(&mut monitor, &operations, now, wall) {
                fault.get_or_insert(error);
                self.fleet.control(Control::Shutdown { force: true });
            }
            if self.stopped(now) {
                marker("stopped");
                if !terminating.load(Ordering::Acquire) {
                    systemctl(&["poweroff", "--no-block"])?;
                }
                return match fault {
                    Some(error) => Err(error).context("Supervisor stopped"),
                    None => Ok(()),
                };
            }
            if fault.is_some() {
                // A failed listener would otherwise spin on a closed channel.
                // Keep processing cleanup replies until drained or forced out.
                sleep(SERVICE_INTERVAL);
                continue;
            }
            match controls.recv_timeout(SERVICE_INTERVAL) {
                Ok(control) => fault = self.control(control).err(),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    fault = Some(anyhow::anyhow!("Console socket closed"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new(SYSTEMCTL)
        .env_clear()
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
    let (session, operations) = Session::connect(profile, disk).inspect_err(|_| {
        marker("service failed");
        message("Unable to start the GitHub service. Check the profile and restart.");
    })?;
    let controls = listen()?;
    systemctl(&["start", "--no-block", "runfob-console.service"])?;
    let terminating = Arc::new(AtomicBool::new(false));
    let registration =
        signal_hook::flag::register(signal_hook::consts::SIGTERM, terminating.clone())?;
    let result = session.supervise(operations, controls, &terminating);
    signal_hook::low_level::unregister(registration);
    result
}
