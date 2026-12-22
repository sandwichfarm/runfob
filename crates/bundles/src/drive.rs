use crate::native;
use anyhow::{Context, Result, ensure};
use runfob_core::TOOLS;
use runfob_media::Extent;
use std::{
    fs::{self, File},
    io::{Seek, SeekFrom},
    path::{Path, PathBuf},
};

const SECTOR: u64 = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Partition {
    number: usize,
    name: String,
    offset: u64,
    length: u64,
    dev: String,
}

#[derive(Clone, Debug)]
pub(super) struct Drive {
    pub(super) state: PathBuf,
    dev: PathBuf,
    sys: PathBuf,
    physical: PathBuf,
    seq: u64,
    name: String,
    size: u64,
    parts: Vec<Partition>,
    check: fn(&File, u64, &str) -> Result<()>,
}

fn read(path: &Path) -> Result<String> {
    let value = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(value.trim_end_matches('\n').to_owned())
}

fn bytes(path: &Path) -> Result<u64> {
    read(path)?
        .parse::<u64>()?
        .checked_mul(SECTOR)
        .context("invalid sector count")
}

fn usb_bus(component: &str) -> bool {
    component
        .strip_prefix("usb")
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

impl Drive {
    pub(super) fn open() -> Result<Self> {
        Self::find(
            Path::new("/run/runfob"),
            Path::new("/sys/class/block"),
            Path::new("/dev"),
            native::check_root,
            native::check_handle,
        )
    }

    pub(super) fn find(
        state: &Path,
        sys: &Path,
        dev: &Path,
        check_root: fn(&Path) -> Result<()>,
        check: fn(&File, u64, &str) -> Result<()>,
    ) -> Result<Self> {
        check_root(state)?;
        let device = read(&state.join("disk"))?;
        let name = device.strip_prefix("/dev/").context("invalid boot drive")?;
        ensure!(
            name.strip_prefix("sd").is_some_and(|tail| {
                (1..=4).contains(&tail.len()) && tail.bytes().all(|b| b.is_ascii_lowercase())
            }),
            "expected a USB mass storage disk"
        );
        let seq: u64 = read(&state.join("diskseq"))?.parse()?;
        let sys = sys.join(name);
        let physical = sys.canonicalize()?;
        ensure!(
            physical
                .iter()
                .any(|part| part.to_str().is_some_and(usb_bus))
                && physical.file_name().and_then(|part| part.to_str()) == Some(name)
                && !sys.join("partition").try_exists()?
                && read(&sys.join("queue/logical_block_size"))? == "512",
            "unexpected USB block device"
        );
        let size = bytes(&sys.join("size"))?;
        let mut disk = Self {
            state: state.into(),
            dev: dev.into(),
            sys,
            physical,
            seq,
            name: name.into(),
            size,
            parts: Vec::new(),
            check,
        };
        ensure!(seq != 0 && disk.present(), "boot drive changed");
        // Only children of this disk count. A matching partition name on
        // another (possibly internal) disk must never be considered.
        for child in fs::read_dir(&disk.sys)? {
            let child = child?;
            let filename = child.file_name();
            if let Some(suffix) = filename.to_str().and_then(|s| s.strip_prefix(name)) {
                let number = suffix.parse::<usize>()?;
                ensure!(
                    (1..=5 + TOOLS.len()).contains(&number) && suffix == number.to_string(),
                    "unexpected partition number"
                );
                disk.parts.push(disk.inspect(number)?);
            }
        }
        disk.parts.sort_by_key(|part| part.number);
        ensure!(
            disk.parts.len() >= 4
                && disk
                    .parts
                    .iter()
                    .enumerate()
                    .all(|(i, part)| part.number == i + 1)
                && disk.parts.iter().take(4).map(|p| p.name.as_str()).eq([
                    "RUNFOB_EFI",
                    "RUNFOB_OS",
                    "RUNFOB_META",
                    "RUNFOB_VAULT"
                ])
                && disk.parts[2].length == 1024 * 1024,
            "unexpected boot partitions"
        );
        Ok(disk)
    }

    fn inspect(&self, number: usize) -> Result<Partition> {
        let node = format!("{}{number}", self.name);
        let path = self.sys.join(&node);
        ensure!(
            path.canonicalize()? == self.physical.join(&node)
                && read(&path.join("partition"))? == number.to_string(),
            "unexpected partition parent"
        );
        let event = read(&path.join("uevent"))?;
        let mut names = event
            .lines()
            .filter_map(|line| line.strip_prefix("PARTNAME="));
        let name = names.next().context("missing partition name")?.to_owned();
        ensure!(names.next().is_none(), "ambiguous partition name");
        Ok(Partition {
            number,
            name,
            offset: bytes(&path.join("start"))?,
            length: bytes(&path.join("size"))?,
            dev: read(&path.join("dev"))?,
        })
    }

    pub(super) fn present(&self) -> bool {
        self.sys
            .canonicalize()
            .is_ok_and(|path| path == self.physical)
            && read(&self.sys.join("diskseq")).is_ok_and(|v| v == self.seq.to_string())
            && bytes(&self.sys.join("size")).is_ok_and(|bytes| bytes == self.size)
    }

    pub(super) fn setting(&self, name: &str) -> Result<String> {
        read(&self.state.join(name))
    }

    pub(super) fn has(&self, id: &str) -> bool {
        let label = label(id);
        self.parts.iter().any(|part| part.name == label)
    }

    pub(super) fn check_layout(&self, extents: &[Extent], minimum: u64) -> Result<()> {
        ensure!(
            self.size >= minimum
                && self.parts.len() == extents.len()
                && self.parts.iter().zip(extents).all(|(part, extent)| {
                    part.name == extent.name
                        && part.offset == extent.offset
                        && part.length == extent.length
                }),
            "USB partitions do not match the signed release and selected toolkits"
        );
        ensure!(self.present(), "boot drive changed");
        Ok(())
    }

    pub(super) fn open_meta(&self) -> Result<File> {
        self.partition("RUNFOB_META", false)
    }

    pub(super) fn partition(&self, label: &str, write: bool) -> Result<File> {
        let part = self
            .parts
            .iter()
            .find(|p| p.name == label)
            .context("missing partition")?;
        ensure!(
            !write || label == "RUNFOB_VAULT",
            "only the profile partition is writable"
        );
        ensure!(
            self.present() && self.inspect(part.number)? == *part,
            "boot drive changed"
        );
        let mut options = File::options();
        options.read(true).write(write);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(
                libc::O_NOFOLLOW | libc::O_NONBLOCK | if write { libc::O_EXCL } else { 0 },
            );
        }
        let mut file = options.open(self.dev.join(format!("{}{}", self.name, part.number)))?;
        (self.check)(&file, self.seq, &part.dev)?;
        ensure!(
            file.seek(SeekFrom::End(0))? == part.length
                && self.present()
                && self.inspect(part.number)? == *part,
            "partition changed during open"
        );
        file.rewind()?;
        Ok(file)
    }
}

pub(super) fn label(id: &str) -> String {
    format!("RUNFOB_{}", id.to_ascii_uppercase())
}
