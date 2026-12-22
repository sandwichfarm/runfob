//! An unprivileged local console. Supervising jobs, persisting the encrypted
//! profile and powering off remain exclusively the supervisor's job.
#![cfg(unix)]

mod audio;
#[cfg(any(test, target_os = "linux"))]
mod controller;
mod display;
#[cfg(any(test, target_os = "linux"))]
mod framebuffer;
#[cfg(target_os = "linux")]
mod gamepad;
mod input;
mod ipc;

use anyhow::{Context, Result, bail};
use audio::Sound;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use display::Display;
use input::{CONNECTING, DISCONNECTED, Input, shortcut};
use ipc::Request;
use runfob_ui::{Action, Control, Panel, Snapshot};
use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGTERM};
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

/// Keep input responsive during a slow request. One status poll and one
/// change may be pending. Serialize changes to avoid overwriting newer edits
/// with an Apply based on a stale settings object.
struct Supervisor {
    send: SyncSender<Request>,
    replies: Receiver<(bool, Option<Snapshot>)>,
    polling: bool,
    changing: bool,
}

impl Supervisor {
    fn new(exchange: impl Fn(Request) -> Result<Snapshot> + Send + 'static) -> Result<Self> {
        let (send, requests) = mpsc::sync_channel::<Request>(2);
        let (reply, replies) = mpsc::sync_channel(2);
        let worker = move || {
            while let Ok(request) = requests.recv() {
                let poll = request.command == Control::Status;
                if reply.send((poll, exchange(request).ok())).is_err() {
                    break;
                }
            }
        };
        thread::Builder::new()
            .name("console-ipc".into())
            .spawn(worker)?;
        Ok(Self {
            send,
            replies,
            polling: false,
            changing: false,
        })
    }

    fn submit(&mut self, request: Request) -> Result<bool> {
        let poll = request.command == Control::Status;
        if self.changing || (poll && self.polling) {
            return Ok(false);
        }
        self.send
            .try_send(request)
            .ok()
            .context("Supervisor worker unavailable")?;
        if poll {
            self.polling = true;
        } else {
            self.changing = true;
        }
        Ok(true)
    }

    fn receive(&mut self) -> Result<Option<(bool, Option<Snapshot>)>> {
        match self.replies.try_recv() {
            Ok((poll, snapshot)) => {
                if poll {
                    self.polling = false;
                } else {
                    self.changing = false;
                }
                Ok(Some((poll, snapshot)))
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => bail!("Supervisor worker stopped"),
        }
    }
}

const WAITING: &str = "Waiting for the previous change. Try again.";

struct Console {
    supervisor: Supervisor,
    input: Input,
    sound: Sound,
    connected: bool,
}

impl Console {
    fn new(supervisor: Supervisor) -> Self {
        let mut input = Input::new();
        input.ui.notice = CONNECTING.into();
        Self {
            supervisor,
            input,
            sound: Sound::new(),
            connected: false,
        }
    }

    fn dispatch(&mut self, request: Option<Request>, silent: bool) -> Result<()> {
        let ui = &mut self.input.ui;
        if !self.connected {
            if ui.panel == Panel::Save {
                ui.handle(Action::Back);
            }
            ui.notice = DISCONNECTED.to_owned();
            return Ok(());
        }
        if let Some(request) = request {
            if !self.supervisor.submit(request)? {
                ui.notice = WAITING.into();
            }
        } else if !silent && ui.panel != Panel::Save && ui.snapshot.settings.sound {
            self.sound.cue(false);
        }
        Ok(())
    }

    fn key(&mut self, key: KeyEvent) -> Result<()> {
        let saving = self.input.ui.panel == Panel::Save;
        let key = if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c')
        {
            KeyEvent::from(KeyCode::Esc)
        } else {
            key
        };
        if !saving && shortcut(key).is_none() {
            return Ok(());
        }
        let request = self.input.keyboard(key);
        self.dispatch(request, saving)
    }

    fn event(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Key(key) => self.key(key)?,
            Event::Resize(_, _) | Event::FocusGained => (),
            Event::FocusLost if self.input.ui.panel == Panel::Save => {
                self.key(KeyCode::Esc.into())?
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn update(&mut self, now: Instant) -> Result<bool> {
        let mut dirty = self.input.expire(now);
        while let Some((poll, snapshot)) = self.supervisor.receive()? {
            if self.connected != snapshot.is_some() {
                if self.connected {
                    eprintln!("runfob-console: supervisor disconnected");
                } else {
                    eprintln!("runfob-console: received supervisor snapshot");
                }
            }
            self.connected = snapshot.is_some();
            if !poll && self.input.ui.notice == WAITING {
                self.input.ui.notice.clear();
            }
            self.input.update(snapshot);
            if !poll && self.connected && self.input.ui.snapshot.settings.sound {
                self.sound.cue(true);
            }
            dirty = true;
        }
        if self.sound.failed(self.input.ui.snapshot.settings.sound) {
            self.input.ui.notice = "Audio unavailable. Check your output device.".into();
            dirty = true;
        }
        Ok(dirty)
    }

    #[cfg(any(test, target_os = "linux"))]
    fn controller(&mut self, connected: bool, active: bool, actions: Vec<Action>) -> Result<bool> {
        if !connected {
            return Ok(std::mem::take(&mut self.input.ui.gamepad));
        }
        if actions.is_empty() || !active {
            return Ok(false);
        }
        // A controller-only operator must be able to leave an unopened
        // keyboard prompt. Once typing begins, only the keyboard can edit,
        // submit or cancel it. Discard the rest of the controller report.
        if self.input.ui.panel == Panel::Save {
            if self.input.ui.mask_len == 0 && actions.contains(&Action::Back) {
                self.key(KeyCode::Esc.into())?;
                self.input.ui.gamepad = true;
                return Ok(true);
            }
            return Ok(false);
        }
        for action in actions {
            let request = self.input.action(action, true);
            self.dispatch(request, false)?;
        }
        Ok(true)
    }
}

fn run_loop(
    mut console: Console,
    mut display: Display,
    stop: &AtomicBool,
    devices: &Path,
) -> Result<()> {
    #[cfg(target_os = "linux")]
    let mut pads = gamepad::Gamepads::default();
    let mut refresh = Instant::now();
    let mut dirty = true;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= refresh {
            console.supervisor.submit(Request::status())?;
            #[cfg(target_os = "linux")]
            if framebuffer::foreground() {
                pads.discover(&devices.join("input"));
            }
            refresh = now + Duration::from_secs(1);
        }
        dirty |= console.update(now)?;
        #[cfg(target_os = "linux")]
        {
            let mut actions = Vec::new();
            let connected = pads.poll(&mut actions);
            let active = !actions.is_empty() && framebuffer::foreground();
            dirty |= console.controller(connected, active, actions)?;
        }
        if dirty {
            display.draw(&console.input.ui, console.connected, devices)?;
            dirty = false;
        }
        if event::poll(Duration::from_millis(32))? {
            dirty |= console.event(event::read()?)?;
        }
    }
    Ok(())
}

pub fn run(args: &[OsString]) -> Result<()> {
    match args {
        [one] if one == "--restore-tty" => return display::restore(),
        [one] if one == "--help" || one == "-h" => {
            println!(
                "Usage: runfob-console [--restore-tty]\nRun the local console on tty1 or restore text mode."
            );
            return Ok(());
        }
        [] => {}
        _ => bail!("Usage: runfob-console [--restore-tty]"),
    }
    serve(Path::new("/dev"), |request| {
        ipc::exchange(Path::new(ipc::CONTROL), request)
    })
}

fn serve(
    devices: &Path,
    exchange: impl Fn(Request) -> Result<Snapshot> + Send + 'static,
) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for signal in [SIGHUP, SIGTERM, SIGINT] {
        signal_hook::flag::register(signal, Arc::clone(&stop))?;
    }
    let display = Display::open()?;
    eprintln!("runfob-console: terminal ready");
    let supervisor = Supervisor::new(exchange)?;
    run_loop(Console::new(supervisor), display, &stop, devices)
}

#[cfg(test)]
mod tests;
