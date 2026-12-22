use anyhow::{Result, ensure};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    execute,
    style::ResetColor,
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use runfob_ui::Ui;
use rustix::termios::{self, InputModes, LocalModes, OptionalActions, OutputModes, QueueSelector};
use std::io::{self, IsTerminal, Stdout};
use std::path::Path;

#[cfg(target_os = "linux")]
use crate::framebuffer::{self, Graphics};

fn flush_input() {
    let _ = termios::tcflush(io::stdin(), QueueSelector::IFlush);
}

/// Also called by systemd ExecStopPost. A fresh process has no copy of
/// Crossterm's original termios state, so repair basic cooked-mode flags.
pub fn restore() -> Result<()> {
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "Console requires a terminal"
    );
    #[cfg(target_os = "linux")]
    let _ = framebuffer::set_graphics(false);
    flush_input();
    let _ = terminal::disable_raw_mode();
    let mut mode = termios::tcgetattr(io::stdin())?;
    mode.input_modes |= InputModes::ICRNL | InputModes::IXON;
    mode.output_modes |= OutputModes::OPOST | OutputModes::ONLCR;
    mode.local_modes |= LocalModes::ISIG
        | LocalModes::ICANON
        | LocalModes::IEXTEN
        | LocalModes::ECHO
        | LocalModes::ECHOE
        | LocalModes::ECHOK;
    termios::tcsetattr(io::stdin(), OptionalActions::Flush, &mode)?;
    leave_screen()?;
    Ok(())
}

fn leave_screen() -> io::Result<()> {
    execute!(
        io::stdout(),
        ResetColor,
        Clear(ClearType::All),
        MoveTo(0, 0),
        Show,
        LeaveAlternateScreen
    )
}

fn enter_screen() -> io::Result<()> {
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        Hide,
        Clear(ClearType::All),
        MoveTo(0, 0)
    )
}

struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        let _ = framebuffer::set_graphics(false);
        flush_input();
        let _ = terminal::disable_raw_mode();
        let _ = leave_screen();
    }
}

pub struct Display {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    #[cfg(target_os = "linux")]
    graphics: Option<Graphics>,
    #[cfg(target_os = "linux")]
    attempted: bool,
    _guard: TerminalGuard,
}

impl Display {
    #[cfg(target_os = "linux")]
    fn redraw_text(&mut self) -> Result<()> {
        // The VT may have changed size while in graphics mode. Invalidate
        // both buffers without querying a cursor that may no longer exist.
        self.terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        execute!(io::stdout(), Hide, Clear(ClearType::All), MoveTo(0, 0))?;
        Ok(())
    }

    pub fn open() -> Result<Self> {
        ensure!(
            io::stdin().is_terminal() && io::stdout().is_terminal(),
            "Console requires a terminal"
        );
        terminal::enable_raw_mode()?;
        let guard = TerminalGuard;
        flush_input();
        #[cfg(target_os = "linux")]
        let _ = framebuffer::set_graphics(false);
        enter_screen()?;
        let terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
        Ok(Self {
            terminal,
            #[cfg(target_os = "linux")]
            graphics: None,
            #[cfg(target_os = "linux")]
            attempted: false,
            _guard: guard,
        })
    }

    pub fn draw(&mut self, ui: &Ui, _received_mode: bool, _devices: &Path) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            if ui.snapshot.mode == runfob_ui::BootMode::Safe {
                if self.graphics.take().is_some() {
                    self.redraw_text()?;
                }
            } else if _received_mode && !self.attempted {
                self.attempted = true;
                self.terminal.draw(|frame| runfob_tui::render(frame, ui))?;
                eprintln!("runfob-console: initializing graphics");
                match Graphics::open(&_devices.join("fb0")) {
                    Ok(graphics) => self.graphics = Some(graphics),
                    Err(error) => eprintln!("runfob-console: using text display ({error})"),
                }
            }
            if let Some(graphics) = &mut self.graphics {
                match graphics.draw(ui) {
                    Ok(()) => return Ok(()),
                    Err(error) => eprintln!("runfob-console: graphics stopped ({error})"),
                }
                self.graphics = None;
                self.redraw_text()?;
            }
        }
        self.terminal.draw(|frame| runfob_tui::render(frame, ui))?;
        Ok(())
    }
}
