use crate::ipc::{MAX_SECRET, Request};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use runfob_ui::{Action, Panel, Ui};
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

/// Repeating a navigation key is useful. Repeating a confirmation, pause
/// or toggle as the operator lets go can reverse a choice or submit it twice.
pub fn shortcut(key: KeyEvent) -> Option<Action> {
    use Action::*;
    if key.kind == KeyEventKind::Release
        || key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
    {
        return None;
    }
    let action = match key.code {
        KeyCode::Up | KeyCode::BackTab => Up,
        KeyCode::Down | KeyCode::Tab => Down,
        KeyCode::Left => Left,
        KeyCode::Right => Right,
        KeyCode::PageUp => PageUp,
        KeyCode::PageDown => PageDown,
        KeyCode::Enter => Enter,
        KeyCode::Esc => Back,
        KeyCode::Char(ch) => match ch.to_ascii_lowercase() {
            's' => Settings,
            'm' => Sound,
            'p' => Pause,
            'r' => Runs,
            'h' => Host,
            'q' => Shutdown,
            'x' => Retry,
            'w' => Worker,
            't' => Period,
            'o' => Order,
            'c' => Chart,
            _ => return None,
        },
        _ => return None,
    };
    (key.kind != KeyEventKind::Repeat
        || matches!(action, Up | Down | Left | Right | PageUp | PageDown))
    .then_some(action)
}

/// Save input stays outside the clonable, printable UI model. Fixed initial
/// capacity prevents reallocation from leaving copies of earlier keystrokes.
pub struct Unlock {
    secret: Zeroizing<String>,
    last_edit: Instant,
    overflow: bool,
}

impl Unlock {
    pub fn new() -> Self {
        Self {
            secret: Zeroizing::new(String::with_capacity(MAX_SECRET)),
            last_edit: Instant::now(),
            overflow: false,
        }
    }

    pub fn clear(&mut self) {
        self.secret.zeroize();
        self.overflow = false;
    }

    pub fn expire(&mut self, ui: &mut Ui, now: Instant) -> bool {
        if ui.panel != Panel::Save || now.duration_since(self.last_edit) < Duration::from_secs(60) {
            return false;
        }
        self.clear();
        ui.handle(Action::Back);
        ui.notice = "Unlock timed out. Select Save defaults to try again.".into();
        true
    }

    pub fn edit(&mut self, ui: &mut Ui, key: KeyEvent) -> Option<Request> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        self.last_edit = Instant::now();
        ui.notice.clear();
        match key.code {
            KeyCode::Esc => {
                self.clear();
                ui.handle(Action::Back);
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.clear(),
            KeyCode::Backspace => {
                self.secret.pop();
                self.overflow = false;
            }
            KeyCode::Enter if key.kind == KeyEventKind::Press && !self.overflow => {
                let command = ui.handle(Action::Enter)?;
                let secret = std::mem::replace(self, Self::new()).secret;
                return Some(Request {
                    command,
                    secret: Some(secret),
                });
            }
            KeyCode::Char(c)
                if !c.is_control() && !key.modifiers.contains(KeyModifiers::CONTROL) =>
            {
                if self.secret.len() + c.len_utf8() <= MAX_SECRET {
                    self.secret.push(c);
                } else {
                    self.overflow = true;
                }
            }
            _ => {}
        }
        ui.mask_len = self.secret.chars().count();
        if self.overflow {
            ui.notice = "Passphrase exceeds 256 bytes. Press Ctrl+U to clear.".into();
        }
        None
    }
}

pub struct Input {
    pub ui: Ui,
    unlock: Unlock,
}

impl Input {
    pub fn new() -> Self {
        Self {
            ui: Ui::default(),
            unlock: Unlock::new(),
        }
    }

    pub fn action(&mut self, action: Action, gamepad: bool) -> Option<Request> {
        if self.ui.panel == Panel::Save {
            return None;
        }
        self.ui.gamepad = gamepad;
        let command = self.ui.handle(action);
        if self.ui.panel == Panel::Save {
            self.unlock = Unlock::new();
        }
        command.map(|command| Request {
            command,
            secret: None,
        })
    }

    pub fn keyboard(&mut self, key: KeyEvent) -> Option<Request> {
        if self.ui.panel == Panel::Save {
            self.ui.gamepad = false;
            return self.unlock.edit(&mut self.ui, key);
        }
        self.action(shortcut(key)?, false)
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        self.unlock.expire(&mut self.ui, now)
    }

    pub fn update(&mut self, snapshot: Option<runfob_ui::Snapshot>) {
        if let Some(snapshot) = snapshot {
            if matches!(self.ui.notice.as_str(), CONNECTING | DISCONNECTED) {
                self.ui.notice.clear();
            }
            self.ui.refresh(snapshot);
        } else {
            if self.ui.panel == Panel::Save {
                self.ui.handle(Action::Back);
            }
            self.ui.snapshot.online = false;
            self.ui.notice = DISCONNECTED.to_owned();
        }
        if self.ui.panel != Panel::Save {
            self.unlock.clear();
        }
    }
}
pub const CONNECTING: &str = "Connecting to supervisor...";

pub const DISCONNECTED: &str = "Supervisor unavailable. Retrying…";

#[cfg(test)]
mod tests;
