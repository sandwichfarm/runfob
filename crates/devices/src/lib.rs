//! Native removable-media writer for runfob. Never accept device paths from input.
//! Inventory and the opened handle must independently agree on the target.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

// The inventory parsers and policy fixtures are tested on every host.
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(any(windows, test))]
mod windows;
#[cfg(windows)]
mod windows_ipc;

#[cfg(target_os = "linux")]
use linux as native;
#[cfg(target_os = "macos")]
use macos as native;
#[cfg(windows)]
use windows as native;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Opaque identity from the native inventory. Never a path to open.
    pub id: String,
    pub model: String,
    pub serial: String,
    pub bytes: u64,
    pub volumes: Vec<String>,
}

impl Device {
    /// The terminal and helper require the same case-sensitive phrase.
    pub fn confirmation(&self) -> String {
        format!("ERASE {}", self.suffix())
    }

    pub fn label(&self) -> String {
        let volumes = if self.volumes.is_empty() {
            "no volumes".into()
        } else {
            self.volumes.join(", ")
        };
        // Use the decimal capacity printed on physical flash drives.
        let capacity = if self.bytes < 1_000_000_000 {
            format!("{:.1} MB", self.bytes as f64 / 1e6)
        } else {
            format!("{:.1} GB", self.bytes as f64 / 1e9)
        };
        format!(
            "{} · USB · {capacity} · …{} · {volumes}",
            self.model,
            self.suffix()
        )
    }

    fn suffix(&self) -> String {
        let mut tail: Vec<char> = self.serial.chars().rev().take(4).collect();
        tail.reverse();
        tail.into_iter().collect::<String>().to_ascii_uppercase()
    }
}

fn displayable(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 512
        && !s.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
}

fn validate_device(device: &Device) -> Result<()> {
    ensure!(
        displayable(&device.id)
            && device
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && displayable(&device.model)
            && displayable(&device.serial)
            && device.serial.len() >= 4
            && device.serial.bytes().all(|c| c.is_ascii_graphic())
            && device.suffix().bytes().all(|c| c.is_ascii_alphanumeric())
            && !device.serial.bytes().all(|c| c == b'0')
            && !["none", "null", "unknown", "default"]
                .contains(&device.serial.to_ascii_lowercase().as_str())
            && device.volumes.len() <= 128
            && device.volumes.iter().all(|v| displayable(v)),
        "missing, ambiguous or unsafe USB identity"
    );
    ensure!(
        device.bytes >= 1024 * 1024 && device.bytes.is_multiple_of(512),
        "invalid USB capacity"
    );
    Ok(())
}

fn unique(devices: &[Device]) -> Vec<Device> {
    devices
        .iter()
        .filter(|d| {
            validate_device(d).is_ok()
                && devices
                    .iter()
                    .filter(|other| {
                        d.id == other.id
                            || d.serial.eq_ignore_ascii_case(&other.serial)
                            || d.suffix() == other.suffix()
                    })
                    .count()
                    == 1
        })
        .cloned()
        .collect()
}

fn exclusions() -> Result<Vec<PathBuf>> {
    Ok(vec![
        std::env::current_dir()?.canonicalize()?,
        std::env::current_exe()?.canonicalize()?,
        staging_parent()?,
    ])
}

/// Inventory physical USB candidates, excluding this executable and working directory.
pub fn discover() -> Result<Vec<Device>> {
    Ok(unique(&native::discover(&exclusions()?)?))
}

fn confirm(device: &Device, confirmed: &str, candidates: &[Device]) -> Result<()> {
    validate_device(device)?;
    ensure!(
        confirmed == device.confirmation(),
        "the confirmation did not match this USB drive"
    );
    ensure!(
        unique(candidates).contains(device),
        "the USB device or its volumes changed, are in use or are no longer eligible. Select the drive again"
    );
    Ok(())
}

mod protocol;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as ipc;
#[cfg(windows)]
use windows_ipc as ipc;

// Keep the installed trust root and the native operation boundaries together.
// The only public entry points use SYSTEM. Tests drive the same transaction
// using signed fixture bytes, pipes and ordinary temporary files.
type Exchange<'a> = dyn FnMut(&mut dyn Write, &mut dyn Read) -> Result<()> + 'a;

struct Operations {
    verify: protocol::Verify,
    discover: protocol::Discover,
    launch: fn(&Path, &mut Exchange<'_>) -> Result<()>,
    staging: fn() -> Result<tempfile::TempDir>,
    acquire: fn(&Device, &[PathBuf], &mut protocol::Writer<'_>) -> Result<()>,
}

const SYSTEM: Operations = Operations {
    verify: runfob_release::Release::verify,
    discover: native::discover,
    launch: |exe, transfer| ipc::launch(exe, transfer),
    staging: ipc::staging_root,
    acquire: |device, exclude, writer| native::operate(device, exclude, writer),
};

impl Operations {
    fn write(
        &self,
        device: &Device,
        confirmed: &str,
        image: &runfob_media::Image<'_>,
        progress: &mut dyn FnMut(&str, u64, u64),
    ) -> Result<()> {
        let mut job = protocol::Prepared::new(
            device,
            confirmed,
            image,
            progress,
            self.verify,
            self.discover,
        )?;
        let executable = std::env::current_exe()?.canonicalize()?;
        (self.launch)(&executable, &mut |output, input| {
            job.exchange(output, input, progress, self.discover)
        })
        .context(
            "USB operation stopped. The drive may be incomplete. Select it again before retrying",
        )
    }

    fn receive(&self, input: &mut dyn Read, output: &mut dyn Write) -> Result<()> {
        let (mut staging, mut acquire) = (self.staging, self.acquire);
        protocol::serve(
            input,
            output,
            &mut staging,
            self.verify,
            self.discover,
            &mut acquire,
        )
    }
}

/// Trusted system volume for the private helper copy of selected payloads.
/// The UI may use this location to check available space before downloading.
pub fn staging_parent() -> Result<PathBuf> {
    ipc::staging_parent()
}

/// Verify local inputs and the latest inventory before requesting administrator
/// rights. Success requires verified media, ejection and clean helper exit.
pub fn write(
    device: &Device,
    confirmed: &str,
    image: &runfob_media::Image<'_>,
    mut progress: impl FnMut(&str, u64, u64),
) -> Result<()> {
    SYSTEM.write(device, confirmed, image, &mut progress)
}

/// Function-pointer form for setup frontends with a dynamic progress sink.
pub fn write_with_progress(
    device: &Device,
    confirmed: &str,
    image: &runfob_media::Image<'_>,
    progress: &mut dyn FnMut(&str, u64, u64),
) -> Result<()> {
    write(device, confirmed, image, progress)
}

/// Entry point exclusively for the hidden __write-device subcommand.
/// Never accept command-line device paths, file paths or release keys.
pub fn helper() -> Result<()> {
    ipc::serve(receive)
}

fn receive(input: &mut dyn Read, output: &mut dyn Write) -> Result<()> {
    SYSTEM.receive(input, output)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn public_inventory_exposes_the_confirmed_usb_fixture() -> Result<()> {
    // macOS's test build binds discovery exclusively to recorded fixtures.
    let inventory = discover()?;
    assert_eq!(inventory.len(), 1);
    let device = &inventory[0];
    let calls = std::cell::Cell::new(0);
    let mut visit = |file: &mut std::fs::File| {
        assert!(file.metadata()?.is_file());
        calls.set(calls.get() + 1);
        Ok(())
    };
    assert!((SYSTEM.acquire)(device, &[PathBuf::from("/source")], &mut visit).is_err());
    assert_eq!(calls.get(), 0);
    (SYSTEM.acquire)(device, &[], &mut visit)?;
    assert_eq!(calls.get(), 1);
    confirm(device, &device.confirmation(), &inventory)
}
