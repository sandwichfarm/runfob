#[cfg(not(test))]
use crate::command::run;
use anyhow::{Context, Result, ensure};
use runfob_core::{Secret, display_text};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;
#[cfg(test)]
use tests::run;
use zeroize::{Zeroize, Zeroizing};

const TTY: &str = "/dev/tty1";
const SERIAL: &str = "/dev/ttyS0";
const LIMIT: usize = 256;

/// A short boot diagnostic for serial consoles. Supply only public events.
pub fn marker(event: &str) {
    if let Ok(mut serial) = device(SERIAL, false) {
        let line = format!("runfob-host: {}\n", display_text(event, 128));
        let _ = serial.write_all(line.as_bytes());
    }
}

/// Show a public status message before handing tty1 over to the live console.
pub fn message(msg: &str) {
    if let Ok(mut tty) = device(TTY, false) {
        let _ = write!(
            tty,
            "\r\x1b[2K\x1b[1;33m  > \x1b[0m{}\r\n",
            display_text(msg, 160)
        );
    }
}

fn device(path: &str, input: bool) -> io::Result<File> {
    // Unit tests use private files in place of hardware. Production paths
    // are fixed above and cannot be changed by profiles or environment.
    #[cfg(test)]
    let path = tests::device_path(path);
    let mut flags = libc::O_NOCTTY | libc::O_NOFOLLOW;
    if !input {
        flags |= libc::O_NONBLOCK;
    }
    OpenOptions::new()
        .read(input)
        .write(true)
        .custom_flags(flags)
        .open(path)
}

/// Wait for a passphrase on the local keyboard only. A non-controlling tty
/// allows the unprivileged graphical console to take ownership after unlock.
pub fn prompt(layout: &mut String) -> Result<Secret> {
    let tty = device(TTY, true).context("Cannot open the local unlock screen")?;
    prompt_on(&tty, layout, &mut load_layout, &mut marker)
}

/// Select the saved console layout after unlock, or restore the last working
/// map if that selection fails. Accept only keymaps supplied by the live image.
pub fn load_layout(layout: &str) -> bool {
    let path = match layout {
        "us" => "/usr/share/keymaps/us.map",
        "de" => "/usr/share/keymaps/de.map",
        "hu" => "/usr/share/keymaps/hu.map",
        _ => return false,
    };
    run(
        "/usr/bin/loadkeys",
        &["-u", "-C", TTY, path],
        Duration::from_secs(5),
    )
}

fn check_tty(result: libc::c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn termios(tty: &File) -> io::Result<libc::termios> {
    let mut attrs = MaybeUninit::uninit();
    // SAFETY: the live fd is borrowed here and tcgetattr initializes attrs on success.
    check_tty(unsafe { libc::tcgetattr(tty.as_raw_fd(), attrs.as_mut_ptr()) })?;
    // SAFETY: tcgetattr succeeded.
    Ok(unsafe { attrs.assume_init() })
}

// A successful tcsetattr can still leave unsupported flag changes unapplied.
// Check both forms of echo and require byte-wise input before showing a field.
fn verify_input_mode(flags: libc::tcflag_t) -> Result<()> {
    ensure!(
        flags & (libc::ECHO | libc::ECHONL | libc::ICANON) == 0,
        "Cannot secure keyboard input"
    );
    Ok(())
}

struct Raw<'a> {
    tty: &'a File,
    previous: libc::termios,
}

impl<'a> Raw<'a> {
    fn enter(tty: &'a File) -> Result<Self> {
        let mut previous = termios(tty)?;
        // Keep echo off during decryption, retries and console startup. Otherwise
        // a slow unlock followed by a second attempt could display plaintext.
        previous.c_lflag &= !(libc::ECHO | libc::ECHONL);
        let mut raw = previous;
        // SAFETY: raw is an initialized termios and tty is a borrowed, live fd.
        unsafe {
            libc::cfmakeraw(&mut raw);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            check_tty(libc::tcsetattr(tty.as_raw_fd(), libc::TCSANOW, &raw))?;
            check_tty(libc::tcflush(tty.as_raw_fd(), libc::TCIFLUSH))?;
        }
        let guard = Self { tty, previous };
        verify_input_mode(termios(tty)?.c_lflag)?;
        Ok(guard)
    }
}

impl Drop for Raw<'_> {
    fn drop(&mut self) {
        // Discard pending keystrokes without waiting for a stalled display to
        // drain. SAFETY: previous was read from the same borrowed fd.
        unsafe {
            libc::tcflush(self.tty.as_raw_fd(), libc::TCIFLUSH);
            libc::tcsetattr(self.tty.as_raw_fd(), libc::TCSANOW, &self.previous);
        }
    }
}

fn prompt_on(
    mut tty: &File,
    layout: &mut String,
    select: &mut dyn FnMut(&str) -> bool,
    signal: &mut dyn FnMut(&str),
) -> Result<Secret> {
    let _mode = Raw::enter(tty)?;
    ensure!(select(layout), "Cannot load the unlock keyboard layout");
    let screen = Screen::new(tty);
    tty.write_all(screen.paint(layout).as_bytes())?;
    signal("unlock ready");

    let mut entry = Zeroizing::new(String::with_capacity(LIMIT));
    let mut too_long = false;
    loop {
        let mut note = "";
        match key(tty)? {
            Key::Submit if !too_long => {
                let check = format!(
                    "\r\x1b[2K\x1b[{}G\x1b[1;33m> \x1b[0mChecking your passphrase...\r\n",
                    screen.x
                );
                tty.write_all(check.as_bytes())?;
                return Ok(Secret::new(std::mem::take(&mut *entry)));
            }
            Key::Layout(next) => {
                entry.zeroize();
                too_long = false;
                if select(next) {
                    next.clone_into(layout);
                    tty.write_all(screen.paint(layout).as_bytes())?;
                    signal(&format!("layout {next}"));
                } else {
                    ensure!(select(layout), "Cannot restore the keyboard layout");
                    note = "Layout unavailable";
                }
            }
            Key::Clear => {
                entry.zeroize();
                too_long = false;
            }
            Key::Erase if too_long => too_long = false,
            Key::Erase => {
                entry.pop();
            }
            Key::Char(c) if !too_long => {
                if entry.len() + c.len_utf8() <= LIMIT {
                    entry.push(c);
                } else {
                    too_long = true;
                }
            }
            _ => {}
        }
        if too_long {
            note = "Too long. Ctrl+U clears";
        }
        tty.write_all(screen.field(entry.chars().count(), note).as_bytes())?;
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Key {
    Char(char),
    Layout(&'static str),
    Submit,
    Clear,
    Erase,
    Ignore,
}

fn key(mut tty: &File) -> io::Result<Key> {
    let mut bytes = Zeroizing::new([0u8; 4]);
    tty.read_exact(&mut bytes[..1])?;
    let width = match bytes[0] {
        b'\r' | b'\n' => return Ok(Key::Submit),
        8 | 127 => return Ok(Key::Erase),
        3 | 21 => return Ok(Key::Clear),
        27 => return escape(tty),
        32..=126 => 1,
        194..=223 => 2,
        224..=239 => 3,
        240..=244 => 4,
        _ => return Ok(Key::Ignore),
    };
    tty.read_exact(&mut bytes[1..width])?;
    Ok(
        match std::str::from_utf8(&bytes[..width])
            .ok()
            .and_then(|s| s.chars().next())
        {
            Some(c) if !c.is_control() => Key::Char(c),
            _ => Key::Ignore,
        },
    )
}

fn escape(mut tty: &File) -> io::Result<Key> {
    let mut buf = [0; 16];
    let mut fd = libc::pollfd {
        fd: tty.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    for i in 0..buf.len() {
        // SAFETY: fd is a single initialized pollfd referring to the open tty.
        if unsafe { libc::poll(&mut fd, 1, 100) } < 1 {
            return Ok(Key::Ignore);
        }
        tty.read_exact(&mut buf[i..=i])?;
        let seq = &buf[..=i];
        // Linux VT uses ESC [[A. Also accept SS3 and numeric CSI function keys.
        match seq {
            b"[" | b"O" | b"[[" => continue,
            b"[[A" | b"OP" | b"[11~" => return Ok(Key::Layout("us")),
            b"[[B" | b"OQ" | b"[12~" => return Ok(Key::Layout("de")),
            b"[[C" | b"OR" | b"[13~" => return Ok(Key::Layout("hu")),
            _ if (0x40..=0x7e).contains(&buf[i]) => return Ok(Key::Ignore),
            _ => {}
        }
    }
    Ok(Key::Ignore)
}

struct Screen {
    x: u16,
    y: u16,
    small: bool,
}

impl Screen {
    fn new(tty: &File) -> Self {
        let mut size = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: ioctl accepts a pointer to a writable winsize for this request.
        unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCGWINSZ, &mut size) };
        let (w, h) = (size.ws_col, size.ws_row);
        let small = w < 60 || h < 17;
        let width = if small { 36 } else { 54 };
        let height = if small { 8 } else { 13 };
        Self {
            x: 1 + w.saturating_sub(width) / 2,
            y: 1 + h.saturating_sub(height) / 2,
            small,
        }
    }

    fn paint(&self, layout: &str) -> String {
        let x = self.x;
        let y = self.y;
        let keyboard = layout.to_ascii_uppercase();
        let mut frame =
            format!("\x1b[0m\x1b[2J\x1b[{y};{x}H\x1b[30;43m o  >_ \x1b[0;1m runfob\x1b[0m");
        let mut line = |row: u16, text: &str| frame.push_str(&format!("\x1b[{row};{x}H{text}"));
        line(y + 2, "\x1b[1mUnlock your drive\x1b[0m");
        if !self.small {
            line(y + 3, "Enter the passphrase you chose during setup.");
            line(y + 4, "Your settings and GitHub credentials stay encrypted");
            line(y + 5, "on the USB drive.");
        }
        line(
            self.row() + 2,
            "\x1b[1;33mEnter\x1b[0m unlock    Ctrl+U clear",
        );
        line(
            self.row() + 3,
            &format!("\x1b[1m{keyboard}\x1b[0m   F1 US   F2 DE   F3 HU"),
        );
        frame.push_str(&self.field(0, ""));
        frame
    }

    fn row(&self) -> u16 {
        self.y + if self.small { 4 } else { 7 }
    }

    fn field(&self, chars: usize, note: &str) -> String {
        let value = if !note.is_empty() {
            format!("\x1b[1;31m{note}\x1b[0m")
        } else if chars > 28 {
            format!("...{}", "*".repeat(25))
        } else {
            "*".repeat(chars)
        };
        format!(
            "\x1b[{};{}H\x1b[2K\x1b[1;33m>\x1b[0m {value}",
            self.row(),
            self.x
        )
    }
}

#[cfg(test)]
mod tests;
