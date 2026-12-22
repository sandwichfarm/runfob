#![forbid(unsafe_code)]
mod args;
mod artifacts;
mod backend;
mod configure;
mod identity;
mod setup;
#[cfg(test)]
mod tests;
mod ui;

use anyhow::{Result, ensure};
use args::{Args, Command};
use backend::{Backend, System};
use clap::Parser;
use std::{
    env,
    ffi::OsStr,
    io::{self, IsTerminal, Write},
    process::ExitCode,
};
use ui::{Terminal, Ui, clean};

fn dispatch(
    args: &Args,
    interactive: bool,
    backend: &mut dyn Backend,
    terminal: &mut dyn Ui,
    output: &mut dyn Write,
) -> Result<()> {
    match &args.command {
        None | Some(Command::Setup) => {
            ensure!(
                interactive,
                "setup needs an interactive terminal. Run `runfob setup` there, or use `runfob plan` without credentials"
            );
            setup::setup(args, backend, terminal)
        }
        Some(Command::Plan) => Ok(writeln!(output, "{}", artifacts::plan(args, backend)?)?),
        Some(Command::Devices) => {
            inventory_notice(terminal, cfg!(windows), false)?;
            let devices = backend.devices()?;
            if devices.is_empty() {
                writeln!(
                    output,
                    "No eligible USB drives. Setup can still create a disk image."
                )?;
            }
            for d in devices {
                writeln!(output, "{}", clean(&d.label()))?;
            }
            Ok(())
        }
        Some(Command::Image { vault, output }) => {
            artifacts::image(args, vault, output, backend, terminal)
        }
    }
}

fn inventory_notice(ui: &mut dyn Ui, windows: bool, setup: bool) -> Result<()> {
    if !windows {
        return Ok(());
    }
    let text = if setup {
        "Windows may request permission to read disk details. Writing requires separate approval after you confirm a USB drive."
    } else {
        "Windows may request permission to read disk details. This command only lists eligible drives."
    };
    ui.show(ui::Kind::Info, text)
}

fn helper_mode(first: Option<&OsStr>, invoke: fn() -> Result<()>) -> Option<ExitCode> {
    if first != Some(OsStr::new("__write-device")) {
        return None;
    }
    Some(if invoke().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn plain_mode(force: bool, interactive: bool, no_color: bool, term: Option<&OsStr>) -> bool {
    force || !interactive || no_color || term == Some(OsStr::new("dumb"))
}

fn error_message(e: &anyhow::Error) -> String {
    // Preserve contextual warnings about incomplete media if a write was interrupted.
    if e.chain().nth(1).is_none()
        && e.downcast_ref::<io::Error>()
            .is_some_and(|err| err.kind() == io::ErrorKind::Interrupted)
    {
        "setup cancelled".into()
    } else {
        clean(&format!("{e:#}"))
    }
}

fn main() -> ExitCode {
    // The elevated operation has its own strict protocol. Never send prompts or banners.
    if let Some(code) = helper_mode(env::args_os().nth(1).as_deref(), runfob_devices::helper) {
        return code;
    }
    let args = Args::parse();
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    let plain = plain_mode(
        args.plain,
        interactive,
        env::var_os("NO_COLOR").is_some(),
        env::var_os("TERM").as_deref(),
    );
    match dispatch(
        &args,
        interactive,
        &mut System::default(),
        &mut Terminal::new(plain),
        &mut io::stdout(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("runfob  {}", error_message(&e));
            ExitCode::FAILURE
        }
    }
}
