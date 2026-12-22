//! Linux USB policy. lsblk supplies the complete dependency tree. sysfs and
//! procfs must independently agree about geometry, mounts and current owners.
use crate::Device;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

mod boot;
#[cfg(target_os = "linux")]
mod platform;
#[cfg(target_os = "linux")]
pub(crate) use platform::{discover, operate};

#[derive(Deserialize)]
struct Inventory {
    blockdevices: Vec<Block>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Block {
    name: String,
    kname: String,
    pkname: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    tran: Option<String>,
    rm: bool,
    ro: bool,
    serial: Option<String>,
    model: Option<String>,
    size: u64,
    start: Option<u64>,
    #[serde(rename = "log-sec")]
    sector: u64,
    #[serde(rename = "maj:min")]
    number: String,
    mountpoints: Vec<Option<String>>,
    fstype: Option<String>,
    label: Option<String>,
    uuid: Option<String>,
    ptuuid: Option<String>,
    partuuid: Option<String>,
    #[serde(default)]
    children: Vec<Block>,
}

#[derive(Default)]
struct Usage {
    /// Kernel major:minor numbers of the installer, its inputs, and active swap.
    protected: BTreeSet<String>,
    /// All mounts visible to this process, including bind mounts.
    mounts: BTreeMap<String, Vec<PathBuf>>,
    boot: boot::Boot,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Candidate {
    disk: Block,
    sysfs: PathBuf,
    sequence: u64,
    usb: [u16; 2],
}

/// Values measured on the exclusive descriptor, independently of lsblk.
#[derive(Clone)]
struct Geometry {
    number: String,
    bytes: u64,
    sequence: u64,
    sector: i32,
    readonly: bool,
}

impl Geometry {
    fn check(&self, target: &Candidate) -> Result<()> {
        target.check_sequence(self.sequence)?;
        ensure!(
            self.number == target.disk.number
                && self.bytes == target.disk.size
                && self.sector == 512
                && !self.readonly,
            "USB identity or capacity changed"
        );
        Ok(())
    }
}

impl Block {
    fn nodes(&self) -> impl Iterator<Item = &Block> {
        std::iter::once(self).chain(&self.children)
    }

    fn mounts(&self) -> impl Iterator<Item = &str> {
        self.mountpoints.iter().filter_map(Option::as_deref)
    }

    fn valid_role(&self, parent: Option<&Block>) -> bool {
        if self.kname != self.name
            || self.ro
            || self.size == 0
            || !self.size.is_multiple_of(512)
            || self.sector != 512
            || !self.number.split_once(':').is_some_and(|(m, n)| {
                m.parse::<u32>().is_ok_and(|v| v != 0) && n.parse::<u32>().is_ok()
            })
        {
            return false;
        }
        match parent {
            None => {
                self.kind == "disk"
                    && self.pkname.is_none()
                    && self.rm
                    && self.tran.as_deref() == Some("usb")
                    && self.kname.strip_prefix("sd").is_some_and(|s| {
                        (1..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_lowercase())
                    })
                    && self.children.len() <= 128
                    && (self.children.is_empty() || self.mounts().next().is_none())
            }
            Some(disk) => {
                self.kind == "part"
                    && self.tran.as_deref().is_none_or(|t| t == "usb")
                    && self.pkname.as_ref() == Some(&disk.kname)
                    && self.kname.strip_prefix(&disk.kname).is_some_and(|s| {
                        s.parse::<u32>().is_ok_and(|n| n > 0)
                            && s.bytes().all(|c| c.is_ascii_digit())
                    })
                    && self.children.is_empty()
            }
        }
    }

    fn check_usage(&self, usage: &Usage) -> Result<()> {
        ensure!(!usage.boot.references(self), "boot or resume device");
        ensure!(!usage.protected.contains(&self.number), "device is in use");
        // Unknown mounted or multi-device filesystems cannot be traced safely.
        ensure!(
            matches!(
                self.fstype.as_deref(),
                Some(
                    "ext2"
                        | "ext3"
                        | "ext4"
                        | "exfat"
                        | "vfat"
                        | "ntfs"
                        | "iso9660"
                        | "udf"
                        | "squashfs"
                        | "hfs"
                        | "hfsplus"
                )
            ) || (self.fstype.is_none() && self.mounts().next().is_none()),
            "unsupported filesystem"
        );
        let mounts = self.mounts().map(PathBuf::from).collect::<Vec<_>>();
        let real = usage
            .mounts
            .get(&self.number)
            .map_or(&[][..], Vec::as_slice);
        ensure!(
            mounts.len() <= 1 && mounts == real,
            "ambiguous mount topology"
        );
        if let Some(path) = mounts.first() {
            ensure!(safe_mount(path), "system or unmanaged mount");
        }
        Ok(())
    }

    fn check_node(&self, dir: &Path) -> Result<()> {
        ensure!(
            attribute(dir, "dev")? == self.number
                && attribute(dir, "ro")? == "0"
                && attribute(dir, "size")?.parse::<u64>()? == self.size / 512
                && fs::read_dir(dir.join("holders"))?.next().is_none(),
            "device geometry changed or device has other owners"
        );
        if let Some(parent) = &self.pkname {
            ensure!(
                attribute(dir, "partition")? == self.kname[parent.len()..]
                    && Some(attribute(dir, "start")?.parse()?) == self.start,
                "partition changed"
            );
        }
        Ok(())
    }
}

fn safe_mount(path: &Path) -> bool {
    ["/media", "/run/media"].iter().any(|base| {
        let Ok(tail) = path.strip_prefix(base) else {
            return false;
        };
        (1..=2).contains(&tail.components().count())
            && tail
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
            && path.to_str().is_some_and(crate::displayable)
    })
}

fn attribute(directory: &Path, name: &str) -> Result<String> {
    Ok(fs::read_to_string(directory.join(name))?.trim().to_owned())
}

// Linux's two "removable" attributes refer to different things. A removable
// medium in a soldered-in USB reader is insufficient evidence of an external
// drive. Check the physical USB device, never its parent hub.
fn usb_identity(block: &Path, serial: &str) -> Result<[u16; 2]> {
    let usb = block
        .ancestors()
        .find(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|s| {
                s.split_once('-').is_some_and(|(bus, ports)| {
                    bus.parse::<u32>().is_ok() && ports.split('.').all(|n| n.parse::<u32>().is_ok())
                })
            })
        })
        .context("missing USB device")?;
    ensure!(
        attribute(usb, "removable")? == "removable" && attribute(usb, "serial")? == serial,
        "unverified external USB serial"
    );
    let vendor = u16::from_str_radix(&attribute(usb, "idVendor")?, 16)?;
    let product = u16::from_str_radix(&attribute(usb, "idProduct")?, 16)?;
    ensure!(vendor != 0, "missing USB vendor");
    Ok([vendor, product])
}

impl Candidate {
    fn check_sequence(&self, actual: u64) -> Result<()> {
        ensure!(actual == self.sequence, "USB reconnected");
        Ok(())
    }

    fn inspect(disk: Block, usage: &Usage, class: &Path, devices: &Path) -> Result<Self> {
        ensure!(
            disk.valid_role(None) && disk.children.iter().all(|p| p.valid_role(Some(&disk))),
            "unsupported or stacked device"
        );
        let mut numbers = BTreeSet::new();
        let mut names = BTreeSet::new();
        for node in disk.nodes() {
            ensure!(
                numbers.insert(&node.number) && names.insert(&node.kname),
                "duplicate device"
            );
            node.check_usage(usage)?;
        }
        let mut extents = disk
            .children
            .iter()
            .map(|p| {
                let start = p.start.context("missing partition start")?;
                let end = start
                    .checked_add(p.size / 512)
                    .context("partition overflow")?;
                ensure!(
                    start > 0 && end <= disk.size / 512,
                    "partition outside the disk"
                );
                Ok((start, end))
            })
            .collect::<Result<Vec<_>>>()?;
        extents.sort_unstable();
        ensure!(
            extents.windows(2).all(|w| w[0].1 <= w[1].0),
            "overlapping partitions"
        );

        // Resolve *only* names whose syntax and parentage were checked above.
        let sysfs = class.join(&disk.kname).canonicalize()?;
        ensure!(
            sysfs.starts_with(devices)
                && sysfs.components().any(|part| {
                    part.as_os_str()
                        .to_str()
                        .and_then(|s| s.strip_prefix("usb"))
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                }),
            "no physical USB ancestry"
        );
        let usb = usb_identity(
            &sysfs,
            disk.serial.as_deref().context("missing USB serial")?,
        )?;
        let sequence: u64 = attribute(&sysfs, "diskseq")?.parse()?;
        ensure!(
            sequence > 0
                && attribute(&sysfs, "removable")? == "1"
                && attribute(&sysfs, "queue/logical_block_size")? == "512"
                && fs::read_dir(sysfs.join("slaves"))?.next().is_none(),
            "unverified removable disk"
        );
        disk.check_node(&sysfs)?;
        let mut partitions = BTreeSet::new();
        for item in fs::read_dir(&sysfs)? {
            let item = item?;
            if item.file_type()?.is_dir() && item.path().join("partition").try_exists()? {
                partitions.insert(item.file_name());
            }
        }
        ensure!(
            partitions.len() == disk.children.len(),
            "partition count changed"
        );
        for part in &disk.children {
            let dir = sysfs.join(&part.kname);
            ensure!(
                partitions.contains(std::ffi::OsStr::new(&part.kname)),
                "partition ancestry changed"
            );
            part.check_node(&dir)?;
        }
        let candidate = Self {
            disk,
            sysfs,
            sequence,
            usb,
        };
        candidate.check_sequence(attribute(&candidate.sysfs, "diskseq")?.parse()?)?;
        crate::validate_device(&candidate.device()?)?;
        Ok(candidate)
    }

    fn device(&self) -> Result<Device> {
        let identity = serde_json::to_vec(&(&self.disk, &self.sysfs, self.sequence, self.usb))?;
        let volumes = self
            .disk
            .nodes()
            .filter(|v| v.pkname.is_some() || v.label.is_some() || v.fstype.is_some())
            .map(|v| v.label.clone().unwrap_or_else(|| v.kname.clone()))
            .collect();
        Ok(Device {
            id: hex::encode(Sha256::digest(identity)),
            model: self.disk.model.clone().context("missing USB model")?,
            serial: self.disk.serial.clone().context("missing USB serial")?,
            bytes: self.disk.size,
            volumes,
        })
    }

    /// The only permitted inventory change during acquisition is the single
    /// mount which the writer just released. Recheck all other attributes.
    fn release_one(&mut self) -> Option<(String, String)> {
        let disk = &mut self.disk;
        let volume = std::iter::once(&mut disk.mountpoints)
            .chain(disk.children.iter_mut().map(|p| &mut p.mountpoints))
            .enumerate()
            .find_map(|(i, mounts)| mounts.pop().flatten().map(|m| (i, m)))?;
        let number = disk.nodes().nth(volume.0)?.number.clone();
        Some((number, volume.1))
    }
}

fn eligible(json: &[u8], usage: &Usage, class: &Path, devices: &Path) -> Result<Vec<Candidate>> {
    let mut inventory = serde_json::from_slice::<Inventory>(json)?.blockdevices;
    let mut counts = BTreeMap::new();
    for disk in &inventory {
        if let Some(serial) = &disk.serial {
            *counts.entry(serial.to_ascii_uppercase()).or_insert(0_u32) += 1;
        }
    }
    let mut result = Vec::new();
    for mut disk in inventory.drain(..) {
        if !disk
            .serial
            .as_ref()
            .is_some_and(|s| counts[&s.to_ascii_uppercase()] == 1)
        {
            continue;
        }
        // Older lsblk releases use [null] for the unmounted state.
        disk.mountpoints.retain(Option::is_some);
        for part in &mut disk.children {
            part.mountpoints.retain(Option::is_some);
        }
        if let Ok(candidate) = Candidate::inspect(disk, usage, class, devices) {
            result.push(candidate);
        }
    }
    Ok(result)
}

fn unescape(path: &str) -> String {
    // mountinfo and /proc/swaps quote space, tab, newline and literal backslash.
    path.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn usage(
    mountinfo: &str,
    swaps: &str,
    mut protected: BTreeSet<String>,
    device_number: fn(&Path) -> Result<String>,
) -> Result<Usage> {
    let mut mounts = BTreeMap::<String, Vec<PathBuf>>::new();
    for line in mountinfo.lines() {
        let mut fields = line.split_whitespace();
        let dev = fields.nth(2).context("invalid mountinfo")?;
        let path = fields.nth(1).context("missing mount path")?;
        ensure!(
            dev.contains(':') && path.starts_with('/'),
            "malformed mountinfo"
        );
        mounts
            .entry(dev.into())
            .or_default()
            .push(unescape(path).into());
    }
    let mut entries = swaps.lines();
    ensure!(
        entries.next().is_some_and(|s| s.starts_with("Filename")),
        "invalid swap list"
    );
    for line in entries {
        let path = line
            .split_whitespace()
            .next()
            .context("invalid swap entry")?;
        ensure!(path.starts_with('/'), "ambiguous swap entry");
        protected.insert(device_number(Path::new(&unescape(path)))?);
    }
    Ok(Usage {
        protected,
        mounts,
        boot: boot::Boot::default(),
    })
}

/// Hold both file descriptors across flush and read-back. The only allowed
/// inventory transition is the normal unmount of an observed child volume.
fn transfer(
    device: &Device,
    mut find: impl FnMut(&Device) -> Result<Candidate>,
    unmount: impl Fn(&Path, &str) -> Result<()>,
    lock: impl FnOnce(&Candidate) -> Result<(File, File)>,
    mut measure: impl FnMut(&File) -> Result<Geometry>,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    let mut target = find(device)?;
    ensure!(
        target.device()? == *device,
        "USB changed before acquisition"
    );
    while let Some((number, path)) = target.release_one() {
        unmount(Path::new(&path), &number)?;
        ensure!(
            find(&target.device()?)? == target,
            "USB changed during unmount"
        );
    }
    let (mut raw, mut eject) = lock(&target)?;
    ensure!(
        find(&target.device()?)? == target,
        "USB changed during acquisition"
    );
    measure(&raw)?.check(&target)?;
    write(&mut raw)?;
    raw.sync_all()?;
    measure(&raw)?.check(&target)?;
    // The pinned SCSI sysfs "delete" handle detaches only this logical unit.
    eject
        .write_all(b"1\n")
        .context("USB verified but the system could not eject it")?;
    Ok(())
}

#[cfg(test)]
mod tests;
