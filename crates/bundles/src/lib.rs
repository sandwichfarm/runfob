//! Bind a live boot to its original USB device and signed worker payloads.
//!
//! The initramfs identifies the boot drive. This crate never searches for a
//! replacement. A [BootDisk] retains metadata only, so dropping the last
//! profile file and completing a RAM mount leaves no open USB handles here.
//!
//! USB mode verifies signed bytes at mount time. The operator must retain
//! physical custody of the drive during use. RAM and download modes put the
//! verified bundles on a private, non-swappable tmpfs.

mod drive;
#[cfg(target_os = "linux")]
mod linux;
mod mounts;
#[cfg(target_os = "linux")]
use linux as native;
#[cfg(not(target_os = "linux"))]
mod native;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use drive::Drive;
pub use mounts::MountError;
use runfob_core::{BootMode, Delivery, Secret, TOOLS, validate_tools};
use runfob_release::Release;
use std::fs::File;

#[derive(Clone, Debug)]
pub struct BootDisk {
    pub mode: BootMode,
    pub release: Release,
    drive: Drive,
}

impl BootDisk {
    /// Authenticate the embedded release before requesting the passphrase.
    pub fn open() -> Result<Self> {
        Self::discover(Drive::open()?, runfob_media::read_meta)
    }

    fn discover(drive: Drive, read_meta: impl FnOnce(File) -> Result<Release>) -> Result<Self> {
        let mode = match drive.setting("mode")?.as_str() {
            "usb" => BootMode::Usb,
            "safe" => BootMode::Safe,
            "ram" => BootMode::Ram,
            _ => anyhow::bail!("invalid boot mode"),
        };
        let release = read_meta(drive.open_meta()?).context("invalid signed release")?;
        ensure!(
            drive.setting("host.sha256")? == release.component("host")?.sha256,
            "the booted system and signed release differ"
        );
        let disk = Self {
            drive,
            release,
            mode,
        };
        // Derive the selection from the physical layout first. Only the
        // encrypted profile can authorize which of these bundles may run.
        let tools: Vec<_> = TOOLS
            .into_iter()
            .filter(|tool| disk.drive.has(tool))
            .map(String::from)
            .collect();
        let delivery = if disk.drive.has("worker") {
            Delivery::Preload
        } else {
            Delivery::Download
        };
        disk.layout(&tools, delivery)?;
        Ok(disk)
    }

    fn layout(&self, tools: &[String], delivery: Delivery) -> Result<()> {
        validate_tools(tools)?;
        let expected = runfob_media::extents(&self.release, tools, delivery)?;
        let minimum = runfob_media::minimum_bytes(&self.release, tools, delivery)?;
        self.drive.check_layout(&expected, minimum)
    }

    /// The caller must drop the file after unlock or save. A write requires
    /// exclusive access to this partition on the original boot device.
    pub fn vault(&self, write: bool) -> Result<File> {
        self.drive.partition("RUNFOB_VAULT", write)
    }

    /// A lightweight poll. All actual opens also verify the kernel handle.
    pub fn present(&self) -> bool {
        self.drive.present()
    }

    /// Verify the selected files before exposing any of them to workers.
    /// On RAM success all backing files are independent of the USB drive.
    /// Failure detaches new mounts in reverse order. A pre-existing mount
    /// directory always blocks a retry, so another session cannot be replaced.
    /// Use `error.downcast_ref::<MountError>()` to choose a recovery action.
    pub fn mount(
        &self,
        tools: &[String],
        delivery: Delivery,
        token: Option<&Secret>,
        progress: impl FnMut(&str),
    ) -> Result<()> {
        self.prepare(&native::Live, tools, delivery, token, progress)
    }
}
