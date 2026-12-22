//! Shared transcript for the inline wizard, accessible numbered menus and tests.
use anyhow::{Result, ensure};
use cliclack::{Theme, ThemeState};
use console::{Style, style};
use runfob_core::Secret;
use std::io::{self, Write};

pub(crate) enum Kind {
    Start,
    Step,
    Info,
    Warning,
    Finish,
}

fn read_answer(mut input: impl io::BufRead, default: &str) -> Result<String> {
    let mut value = String::new();
    ensure!(
        input.read_line(&mut value)? > 0,
        "input closed, setup cancelled"
    );
    let value = value.trim_end_matches(['\r', '\n']);
    Ok(if value.is_empty() { default } else { value }.to_owned())
}

pub(crate) trait Ui {
    fn show(&mut self, kind: Kind, message: &str) -> Result<()>;
    fn choose(&mut self, title: &str, items: &[String], initial: usize) -> Result<usize>;
    fn multiple(&mut self, title: &str, items: &[String], initial: &[usize]) -> Result<Vec<usize>>;
    fn input(&mut self, title: &str, default: &str) -> Result<String>;
    fn secret(&mut self, title: &str) -> Result<Secret>;
    fn progress(&mut self, phase: &str, done: u64, total: u64);
}

/// Keep control sequences and direction overrides in device or remote labels
/// from rewriting the operation the user is being asked to confirm.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| {
            let formatting = matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
            if c.is_control() || formatting {
                '�'
            } else {
                c
            }
        })
        .collect()
}

struct Fob;

impl Theme for Fob {
    fn bar_color(&self, state: &ThemeState) -> Style {
        Style::new().color256(match state {
            ThemeState::Active => 209,
            ThemeState::Submit => 244,
            ThemeState::Cancel => 203,
            ThemeState::Error(_) => 222,
        })
    }

    fn state_symbol_color(&self, state: &ThemeState) -> Style {
        if matches!(state, ThemeState::Submit) {
            Style::new().color256(222)
        } else {
            self.bar_color(state)
        }
    }

    fn radio_symbol(&self, state: &ThemeState, selected: bool) -> String {
        if !matches!(state, ThemeState::Active) {
            return String::new();
        }
        if selected {
            style("●").color256(209).to_string()
        } else {
            style("○").dim().to_string()
        }
    }

    fn checkbox_symbol(&self, state: &ThemeState, selected: bool, active: bool) -> String {
        if !matches!(state, ThemeState::Active | ThemeState::Error(_)) {
            return String::new();
        }
        let mark = if selected { "[✓]" } else { "[ ]" };
        if active {
            style(mark).color256(209).bold().to_string()
        } else if selected {
            style(mark).color256(222).to_string()
        } else {
            style(mark).dim().to_string()
        }
    }

    fn info_symbol(&self) -> String {
        style("›").color256(222).to_string()
    }
}

pub(crate) struct Terminal {
    plain: bool,
    last: Option<(String, u64)>,
}

impl Terminal {
    pub fn new(plain: bool) -> Self {
        if !plain {
            cliclack::set_theme(Fob);
        }
        Self { plain, last: None }
    }

    fn menu(title: &str, items: &[String]) -> io::Result<()> {
        let mut out = io::stderr().lock();
        writeln!(out, "{title}")?;
        for (i, label) in items.iter().enumerate() {
            writeln!(out, "  {}. {label}", i + 1)?;
        }
        Ok(())
    }

    fn numbers(&mut self, count: usize, initial: &[usize], multi: bool) -> Result<Vec<usize>> {
        let default = if initial.is_empty() {
            "none".into()
        } else {
            initial
                .iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        let prompt = if multi {
            "Numbers separated by commas, or none"
        } else {
            "Number"
        };
        loop {
            let raw = self.input(prompt, &default)?;
            if let Some(selected) = numbers(&raw, count, multi) {
                return Ok(selected);
            }
            self.show(Kind::Warning, "Choose a listed number once per item.")?;
        }
    }
}

pub(crate) fn numbers(raw: &str, count: usize, multi: bool) -> Option<Vec<usize>> {
    if multi && raw == "none" {
        return Some(vec![]);
    }
    let mut selected = vec![];
    for item in raw.split(',') {
        let index = item.trim().parse::<usize>().ok()?.checked_sub(1)?;
        if index >= count || selected.contains(&index) || (!multi && !selected.is_empty()) {
            return None;
        }
        selected.push(index);
    }
    selected.sort_unstable();
    Some(selected)
}

impl Ui for Terminal {
    fn show(&mut self, kind: Kind, message: &str) -> Result<()> {
        self.last = None;
        if self.plain {
            writeln!(io::stderr(), "{message}")?;
        } else {
            match kind {
                Kind::Start => cliclack::intro(style(message).color256(209).bold())?,
                Kind::Step => cliclack::log::step(style(message).color256(209).bold())?,
                Kind::Info => cliclack::log::info(message)?,
                Kind::Warning => cliclack::log::warning(message)?,
                Kind::Finish => cliclack::outro(style(message).color256(222).bold())?,
            }
        }
        Ok(())
    }

    fn choose(&mut self, title: &str, items: &[String], initial: usize) -> Result<usize> {
        if self.plain {
            Self::menu(title, items)?;
            return Ok(self.numbers(items.len(), &[initial], false)?[0]);
        }
        let mut prompt = cliclack::select(title).initial_value(initial).max_rows(8);
        for (index, label) in items.iter().enumerate() {
            prompt = prompt.item(index, label, "");
        }
        Ok(prompt.interact()?)
    }

    fn multiple(&mut self, title: &str, items: &[String], initial: &[usize]) -> Result<Vec<usize>> {
        if self.plain {
            Self::menu(title, items)?;
            return self.numbers(items.len(), initial, true);
        }
        let title = format!("{title}\nType to filter · ↑↓ move · Space toggle · Enter accept");
        let mut prompt = cliclack::multiselect(title)
            .required(false)
            .initial_values(initial.to_vec())
            .filter_mode();
        for (index, label) in items.iter().enumerate() {
            prompt = prompt.item(index, label, "");
        }
        Ok(prompt.interact()?)
    }

    fn input(&mut self, title: &str, default: &str) -> Result<String> {
        if !self.plain {
            return Ok(cliclack::input(title)
                .required(false)
                .default_input(default)
                .interact()?);
        }
        let hint = if default.is_empty() {
            String::new()
        } else {
            format!(" [{default}]")
        };
        write!(io::stderr(), "{title}{hint} > ")?;
        io::stderr().flush()?;
        read_answer(io::stdin().lock(), default)
    }

    fn secret(&mut self, title: &str) -> Result<Secret> {
        // Read from the controlling terminal with echo off, including in plain mode.
        let prompt = if self.plain {
            format!("{title} (hidden) > ")
        } else {
            format!(
                "{}  {title} {}  ",
                style("◆").color256(209),
                style("(hidden)").dim()
            )
        };
        Ok(Secret::new(rpassword::prompt_password(prompt)?))
    }

    fn progress(&mut self, phase: &str, done: u64, total: u64) {
        let pct = (done.min(total) as u128 * 100 / total.max(1) as u128) as u64;
        let step = if self.plain { 25 } else { 5 };
        if let Some((name, previous)) = &self.last
            && name == phase
            && pct / step == previous / step
        {
            return;
        }
        self.last = Some((phase.to_owned(), pct));
        if self.plain {
            let _ = writeln!(io::stderr(), "{phase}  {pct:3}%");
        } else {
            let bars = (pct / 5) as usize;
            let meter = format!(
                "{}{}",
                style("━".repeat(bars)).color256(209),
                style("─".repeat(20 - bars)).dim()
            );
            let end = if pct == 100 { "\n" } else { "" };
            let _ = write!(io::stderr(), "\r\x1b[2K│  {meter}  {pct:3}%  {phase}{end}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_input_stream_cannot_confirm_a_default() {
        assert!(read_answer(&b""[..], "accept").is_err());
        assert_eq!(read_answer(&b"\r\n"[..], "accept").unwrap(), "accept");
        assert_eq!(read_answer(&b" other \n"[..], "").unwrap(), " other ");
    }

    #[test]
    fn numbered_menus_require_unique_in_bounds_choices() {
        for raw in ["0", "4", "-1", "", "2,2", "2,", "bogus"] {
            assert_eq!(numbers(raw, 3, true), None);
        }
        assert_eq!(numbers("none", 3, false), None);
        assert_eq!(numbers("1,2", 3, false), None);
        assert_eq!(numbers("2, 1", 3, true), Some(vec![0, 1]));
        assert_eq!(numbers("none", 3, true), Some(vec![]));
    }

    #[test]
    fn theme_retains_visible_state_without_color() {
        assert!(
            Fob.checkbox_symbol(&ThemeState::Submit, true, true)
                .is_empty()
        );
        assert!(Fob.radio_symbol(&ThemeState::Cancel, false).is_empty());
        assert!(Fob.radio_symbol(&ThemeState::Active, true).contains('●'));
        assert!(Fob.radio_symbol(&ThemeState::Active, false).contains('○'));
        assert!(Fob.info_symbol().contains('›'));
        assert!(
            Fob.checkbox_symbol(&ThemeState::Active, true, false)
                .contains('✓')
        );
        assert!(
            Fob.checkbox_symbol(&ThemeState::Active, false, false)
                .contains("[ ]")
        );
        assert!(
            Fob.checkbox_symbol(&ThemeState::Error(String::new()), false, true)
                .contains("[ ]")
        );
        assert_ne!(
            Fob.bar_color(&ThemeState::Active),
            Fob.bar_color(&ThemeState::Submit)
        );
        assert_ne!(
            Fob.state_symbol_color(&ThemeState::Submit),
            Fob.bar_color(&ThemeState::Submit)
        );
        assert_ne!(
            Fob.state_symbol_color(&ThemeState::Error(String::new())),
            Fob.bar_color(&ThemeState::Cancel)
        );
    }

    #[cfg(windows)]
    #[test]
    fn detached_windows_prompts() -> Result<()> {
        use std::{
            env,
            io::IsTerminal,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };

        // Run only the renderer, with no backend. DETACHED_PROCESS removes the
        // controlling console, including when Cargo itself is run interactively.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const MODE: &str = "RUNFOB_TEST_RENDERER";
        if let Ok(mode) = env::var(MODE) {
            assert!(!io::stdin().is_terminal() && !io::stderr().is_terminal());
            assert!(std::fs::File::open("CONIN$").is_err());
            let plain = mode == "plain";
            let mut ui = Terminal::new(plain);
            ui.show(Kind::Start, "runfob")?;
            ui.show(Kind::Step, "One")?;
            ui.show(Kind::Info, "Example")?;
            ui.show(Kind::Warning, "Test session")?;
            let items = ["First".to_owned(), "Second".to_owned()];
            if plain {
                assert_eq!(ui.choose("Select one", &items, 0)?, 1);
                assert_eq!(ui.multiple("Select many", &items, &[])?, vec![0, 1]);
                assert_eq!(ui.multiple("Keep choices", &items, &[1])?, vec![1]);
                assert_eq!(ui.input("Repository", "")?, "example");
            } else {
                // Losing the terminal must never silently select a default.
                for error in [
                    ui.choose("Select one", &items, 0).unwrap_err(),
                    ui.multiple("Select many", &items, &[0]).unwrap_err(),
                    ui.input("Repository", "default").unwrap_err(),
                ] {
                    assert_eq!(
                        error.downcast::<io::Error>()?.kind(),
                        io::ErrorKind::NotConnected
                    );
                }
            }
            // Hidden prompts must refuse redirected input and leave it unread.
            assert!(ui.secret("Sample token").is_err());
            assert_eq!(read_answer(io::stdin().lock(), "")?, "sentinel");
            assert!(read_answer(io::stdin().lock(), "default").is_err());
            for done in [0, 1, 5, 25, 100, 120] {
                ui.progress("Copy", done, 100);
            }
            return ui.show(Kind::Finish, "Renderer complete");
        }

        for mode in ["plain", "color"] {
            let mut child = Command::new(env::current_exe()?)
                .args([
                    "--exact",
                    "ui::tests::detached_windows_prompts",
                    "--nocapture",
                ])
                .env(MODE, mode)
                .creation_flags(DETACHED_PROCESS)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("launch detached Windows prompt test");
            let answers = if mode == "plain" {
                "3\r\n2\r\n1,1\r\n2,1\r\n\r\nexample\r\nsentinel\r\n"
            } else {
                "sentinel\r\n"
            };
            let sent = child.stdin.take().unwrap().write_all(answers.as_bytes());
            let output = child.wait_with_output()?;
            let text = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{mode}: {text}");
            sent?;
            assert!(text.contains("Renderer complete"));
            assert!(!text.contains("sentinel"));
            assert_eq!(text.matches("100%").count(), 1);
            if mode == "plain" {
                assert!(!text.contains('\x1b'));
                assert!(text.contains("2. Second"));
                assert_eq!(text.matches("Choose a listed number").count(), 2);
                assert_eq!(text.matches("Copy").count(), 3);
            } else {
                assert!(text.contains("  5%  Copy"));
                assert_eq!(text.matches("Copy").count(), 4);
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn interactive_prompts() -> Result<()> {
        use expectrl::{Expect, Session};
        use std::{env, process::Command, time::Duration};

        // The child runs the actual renderer on a controlling terminal. Its test
        // flow has no backend, so it cannot make network calls or touch disks.
        if let Some(mode) = env::var_os("RUNFOB_TEST_RENDERER") {
            let plain = mode == "plain";
            let mut ui = Terminal::new(plain);
            ui.show(Kind::Start, "runfob")?;
            ui.show(Kind::Step, "One")?;
            ui.show(Kind::Info, "Example")?;
            ui.show(Kind::Warning, "Test session")?;
            let items = ["First".to_owned(), "Second".to_owned()];
            assert_eq!(ui.choose("Select one", &items, 0)?, 1);
            assert_eq!(ui.multiple("Select many", &items, &[])?, vec![0]);
            assert_eq!(ui.input("Repository", "")?, "example");
            assert_eq!(ui.secret("Sample token")?.expose(), "fixture-hidden");
            ui.progress("Copy", 0, 100);
            ui.progress("Copy", 1, 100);
            ui.progress("Copy", 100, 100);
            ui.show(Kind::Finish, "Renderer complete")?;
            return Ok(());
        }
        for mode in ["plain", "color"] {
            let mut command = Command::new(env::current_exe()?);
            command
                .args(["--exact", "ui::tests::interactive_prompts", "--nocapture"])
                .env("RUNFOB_TEST_RENDERER", mode)
                .env("TERM", "xterm-256color")
                .env_remove("NO_COLOR");
            let mut child = Session::spawn(command)?;
            child.set_expect_timeout(Some(Duration::from_secs(8)));
            let intro = child.expect("Select one")?;
            if mode == "plain" {
                assert!(!intro.before().contains(&0x1b));
                child.expect("Number [1]")?;
                child.send_line("3")?;
                child.expect("Number [1]")?;
                child.send_line("2")?;
                child.expect("Numbers separated")?;
                child.send_line("1")?;
            } else {
                child.expect("Second")?;
                child.send("\x1b[B\r")?;
                child.expect("Select many")?;
                child.expect("Second")?;
                child.send("Fir \r")?;
            }
            child.expect("Repository")?;
            child.send_line("example")?;
            child.expect("(hidden)")?;
            // Let the OS switch the controlling terminal to no-echo mode.
            std::thread::sleep(Duration::from_millis(40));
            child.send_line("fixture-hidden")?;
            let done = child.expect("Renderer complete")?;
            assert!(!String::from_utf8_lossy(done.before()).contains("fixture-hidden"));
            child.expect("test result: ok")?;
            child.expect(expectrl::Eof)?;
        }
        Ok(())
    }
}
