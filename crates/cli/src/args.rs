use clap::{Parser, Subcommand};
use runfob_core::{Delivery, MAX_WORKERS, TOOLS};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "runfob",
    version,
    about = "Prepare a live USB for trusted private GitHub Actions jobs",
    after_help = "Without a command, runfob starts setup. Credentials are only read in a terminal."
)]
pub(crate) struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Select a comma-separated list from node,python,rust,native or none.
    #[arg(long, global = true, value_parser = tools, value_name = "LIST")]
    pub tools: Option<Toolkits>,

    /// Preload bundles on USB or download them into RAM at boot.
    #[arg(long, global = true, value_parser = delivery, value_name = "preload|download")]
    pub delivery: Option<Delivery>,

    /// Limit workers, or let the live host choose the capacity.
    #[arg(long, global = true, value_parser = workers, value_name = "auto|1..16")]
    pub workers: Option<u8>,

    /// Read a signed release and its selected components from this directory.
    #[arg(long, global = true, value_name = "DIR")]
    pub release_dir: Option<PathBuf>,

    /// Prompt in setup for a separate, read-only release token.
    #[arg(long, global = true)]
    pub private_release: bool,

    /// Use numbered menus without color or cursor movement.
    #[arg(long, global = true)]
    pub plain: bool,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Walk through setup, then write a USB drive or a new image.
    Setup,
    /// Show the proposed layout without collecting credentials or writing files.
    Plan,
    /// List eligible USB drives without opening them for writing.
    Devices,
    /// Assemble a new disk image from a signed local release and an encrypted profile.
    Image {
        /// Pre-encrypted runfob profile partition.
        #[arg(long, value_name = "FILE")]
        vault: PathBuf,
        /// New image path. Existing files are never replaced.
        #[arg(long, value_name = "FILE")]
        output: PathBuf,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Toolkits(pub Vec<String>);

pub(crate) fn tools(value: &str) -> Result<Toolkits, String> {
    if value == "none" {
        return Ok(Toolkits::default());
    }
    let mut selected = Vec::new();
    for name in value.split(',') {
        if !TOOLS.contains(&name) || selected.contains(&name) {
            return Err("choose unique items from node,python,rust,native or use none".into());
        }
        selected.push(name);
    }
    Ok(Toolkits(
        TOOLS
            .into_iter()
            .filter(|t| selected.contains(t))
            .map(str::to_owned)
            .collect(),
    ))
}

fn delivery(value: &str) -> Result<Delivery, String> {
    match value {
        "preload" => Ok(Delivery::Preload),
        "download" => Ok(Delivery::Download),
        _ => Err("choose preload or download".into()),
    }
}

pub(crate) fn workers(value: &str) -> Result<u8, String> {
    if value == "auto" {
        return Ok(0);
    }
    if value.bytes().all(|c| c.is_ascii_digit())
        && let Ok(count @ 1..=MAX_WORKERS) = value.parse::<u8>()
    {
        return Ok(count);
    }
    Err(format!("enter auto or a number from 1 to {MAX_WORKERS}"))
}

pub(crate) fn worker_label(workers: u8) -> String {
    if workers == 0 {
        "auto".into()
    } else {
        workers.to_string()
    }
}
