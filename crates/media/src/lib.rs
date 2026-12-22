//! Plan, write and verify a runfob drive without opening any destination paths.
//!
//! The caller owns target selection, exclusive access, confirmation, and ejection.
//! This crate works only on the opened handle and never resizes it.
#![forbid(unsafe_code)]

mod tables;
#[cfg(test)]
mod tests;
mod transfer;

use anyhow::{Context, Result, ensure};
use runfob_core::{Delivery, TOOLS};
use runfob_release::{Component, Release};
use runfob_vault::VAULT_BYTES;
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};
use tables::Tables;
use transfer::Region;

const SECTOR: u64 = 512;
const MIB: u64 = 1024 * 1024;
const SIGNATURE: usize = 64;
const LENGTH: usize = 4;
const MAX_JSON: usize = MIB as usize - LENGTH - SIGNATURE;

/// A verified release, its staged payloads and the full encrypted vault image.
/// The component files live directly inside `dir`.
pub struct Image<'a> {
    pub release: &'a Release,
    pub dir: &'a Path,
    pub vault: &'a [u8],
    pub tools: &'a [String],
    pub delivery: Delivery,
}

enum Payload<'a> {
    File(&'a Component),
    Metadata,
    Vault,
}

/// The GPT partition label and its byte range on the whole disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extent {
    pub name: String,
    pub offset: u64,
    pub length: u64,
}

struct Partition<'a> {
    extent: Extent,
    payload: Payload<'a>,
}

struct Layout<'a> {
    partitions: Vec<Partition<'a>>,
    minimum: u64,
    file_bytes: u64,
}

impl<'a> Layout<'a> {
    fn new(release: &'a Release, tools: &[String], delivery: Delivery) -> Result<Self> {
        ensure!(tools.len() <= TOOLS.len(), "too many toolkits");
        for (index, tool) in tools.iter().enumerate() {
            ensure!(TOOLS.contains(&tool.as_str()), "unknown toolkit");
            ensure!(!tools[..index].contains(tool), "duplicate toolkit");
        }

        let mut layout = Self {
            partitions: Vec::new(),
            minimum: MIB,
            file_bytes: 0,
        };
        layout.push("EFI", Payload::File(release.component("efi")?));
        layout.push("OS", Payload::File(release.component("host")?));
        layout.push("META", Payload::Metadata);
        layout.push("VAULT", Payload::Vault);

        // Manifest validation guarantees all seven components are present.
        // The layout is stable regardless of the order of the selections.
        if delivery == Delivery::Preload {
            layout.push("WORKER", Payload::File(release.component("worker")?));
            for id in TOOLS {
                if tools.iter().any(|tool| tool == id) {
                    layout.push(
                        &id.to_ascii_uppercase(),
                        Payload::File(release.component(id)?),
                    );
                }
            }
        }
        // Leave the last MiB free for the backup GPT even on a minimal image.
        layout.minimum += MIB;
        Ok(layout)
    }

    fn push(&mut self, suffix: &str, payload: Payload<'a>) {
        // Release validation bounds each signed file to less than 2 GiB.
        let length = match payload {
            Payload::File(component) => {
                self.file_bytes += component.bytes;
                component.bytes.next_multiple_of(MIB)
            }
            Payload::Metadata => MIB,
            Payload::Vault => VAULT_BYTES,
        };
        self.partitions.push(Partition {
            extent: Extent {
                name: format!("RUNFOB_{suffix}"),
                offset: self.minimum,
                length,
            },
            payload,
        });
        self.minimum += length;
    }
}

/// Exact partition order and aligned byte ranges expected at boot.
pub fn extents(release: &Release, tools: &[String], delivery: Delivery) -> Result<Vec<Extent>> {
    Ok(Layout::new(release, tools, delivery)?
        .partitions
        .into_iter()
        .map(|part| part.extent)
        .collect())
}

/// Minimum capacity for these selections, including alignment and both GPTs.
pub fn minimum_bytes(release: &Release, tools: &[String], delivery: Delivery) -> Result<u64> {
    Ok(Layout::new(release, tools, delivery)?.minimum)
}

impl Image<'_> {
    /// Write to a pre-sized file or an exclusively acquired 512-byte-sector device.
    /// Open the handle for random read/write access with append mode disabled.
    /// The device adapter must establish the exact capacity on the same handle.
    /// Progress reports a phase name, completed bytes and total bytes for that phase.
    pub fn write(
        &self,
        target: &mut File,
        capacity: u64,
        mut progress: impl FnMut(&str, u64, u64),
    ) -> Result<()> {
        self.write_checked(target, capacity, |phase, done, total| {
            progress(phase, done, total);
            Ok(())
        })
    }

    /// Like [Self::write], with a fallible progress channel. If the caller
    /// disconnects, stop the transfer and report an incomplete drive.
    pub fn write_checked(
        &self,
        target: &mut File,
        capacity: u64,
        mut progress: impl FnMut(&str, u64, u64) -> Result<()>,
    ) -> Result<()> {
        self.write_to(target, capacity, &mut progress)
    }

    fn write_to(
        &self,
        target: &mut File,
        capacity: u64,
        progress: &mut dyn FnMut(&str, u64, u64) -> Result<()>,
    ) -> Result<()> {
        let layout = Layout::new(self.release, self.tools, self.delivery)?;
        ensure!(
            capacity >= layout.minimum,
            "target needs at least {} bytes",
            layout.minimum
        );
        ensure!(
            capacity.is_multiple_of(SECTOR) && capacity <= i64::MAX as u64,
            "unsupported target geometry"
        );
        check_target_length(target, capacity)?;
        ensure!(
            fs::symlink_metadata(self.dir)?.is_dir(),
            "expected a staging directory"
        );
        runfob_vault::check_image(self.vault).context("invalid encrypted vault")?;

        let tables = Tables::build(capacity, &layout.partitions)?;
        let metadata = encode_meta(self.release);
        let mut regions = Vec::new();
        let mut checked = 0;
        progress("Checking files", 0, layout.file_bytes)?;
        for part in &layout.partitions {
            let extent = &part.extent;
            let region = match part.payload {
                Payload::File(component) => {
                    // The release fixes each filename. Keep this same verified
                    // handle open through the transfer, even if a path changes.
                    let mut status = Ok(());
                    let file = self
                        .release
                        .open_verified(&component.id, &self.dir.join(&component.filename), |n| {
                            if status.is_ok() {
                                status = progress("Checking files", checked + n, layout.file_bytes);
                            }
                        })
                        .with_context(|| format!("checking {}", component.filename))?;
                    status?;
                    checked += component.bytes;
                    Region::file(extent, file, component)
                }
                Payload::Metadata => Region::memory(&extent.name, extent.offset, &metadata),
                Payload::Vault => Region::memory(&extent.name, extent.offset, self.vault),
            };
            regions.push(region);
        }

        // Publish the partition map last, after all payload writes succeeded.
        regions.push(Region::memory(
            "backup GPT",
            capacity - tables.backup.len() as u64,
            &tables.backup,
        ));
        regions.push(Region::memory(
            "protective MBR and primary GPT",
            0,
            &tables.primary,
        ));
        // Verification of large staged files can take several minutes.
        check_target_length(target, capacity)?;
        transfer::write_and_verify(target, capacity, &mut regions, progress)
            .context("drive incomplete or unverified")
    }
}

fn check_target_length(target: &File, capacity: u64) -> Result<()> {
    // Raw handles may not have filesystem metadata. Their capacity is
    // established by the platform adapter and both ends are probed before I/O.
    if let Ok(metadata) = target.metadata()
        && metadata.is_file()
    {
        ensure!(metadata.len() == capacity, "target file size changed");
    }
    Ok(())
}

fn encode_meta(release: &Release) -> Vec<u8> {
    // The verified release JSON is capped at 64 KiB with a 64-byte signature.
    let mut bytes = vec![0; MIB as usize];
    let end = LENGTH + release.json.len();
    bytes[..LENGTH].copy_from_slice(&(release.json.len() as u32).to_le_bytes());
    bytes[LENGTH..end].copy_from_slice(&release.json);
    bytes[end..end + SIGNATURE].copy_from_slice(&release.signature);
    bytes
}

/// Authenticate RUNFOB_META with the release key embedded in the binary.
/// `reader` starts at the first byte of this partition. Never parse an
/// unauthenticated manifest or reserialize it before signature verification.
pub fn read_meta(reader: impl Read) -> Result<Release> {
    let (json, signature) = read_signed(reader)?;
    Release::verify(&json, &signature)
}

fn read_signed(mut reader: impl Read) -> Result<(Vec<u8>, [u8; SIGNATURE])> {
    let mut prefix = [0; LENGTH];
    reader.read_exact(&mut prefix)?;
    let length = u32::from_le_bytes(prefix) as usize;
    ensure!((1..=MAX_JSON).contains(&length), "invalid metadata length");
    let mut json = vec![0; length];
    let mut signature = [0; SIGNATURE];
    reader.read_exact(&mut json)?;
    reader.read_exact(&mut signature)?;
    Ok((json, signature))
}
