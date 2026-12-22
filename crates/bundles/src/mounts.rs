use crate::{BootDisk, drive::label};
use anyhow::{Context, Result, ensure};
use runfob_core::{BootMode, Delivery, Secret, TOOLS};
use runfob_release::{Component, Release};
use std::{
    fs::{self, File},
    io::{self, Seek},
    path::{Path, PathBuf},
};
use thiserror::Error;

/// Downcast the error returned by [BootDisk::mount] for the operator prompt.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MountError {
    #[error("Not enough free memory for the bundles and one worker")]
    Memory,
    #[error("Cannot download bundles. Check the network and release access")]
    Network,
    #[error("The boot drive was removed or changed")]
    Media,
    #[error("Bundle verification failed. Prepare the USB again")]
    Invalid,
    #[error("Cannot prepare the worker filesystems")]
    System,
}

/// Only a digest mismatch calls for rebuilding a preloaded bundle. An I/O
/// failure can mean removal or exhausted tmpfs space during a RAM copy.
pub(super) fn transfer_error(error: anyhow::Error, present: bool) -> anyhow::Error {
    let category = if !present {
        MountError::Media
    } else {
        match error.downcast_ref::<io::Error>().map(io::Error::kind) {
            Some(io::ErrorKind::StorageFull | io::ErrorKind::OutOfMemory) => MountError::Memory,
            Some(io::ErrorKind::UnexpectedEof) | None => MountError::Invalid,
            Some(_) => MountError::System,
        }
    };
    error.context(category)
}

pub(super) trait MountOps {
    fn available(&self) -> Result<u64>;
    fn tmpfs(&self, dir: &Path, bytes: u64) -> Result<()>;
    fn squashfs(&self, dir: &Path, source: &File, bytes: u64) -> Result<()>;
    fn unmount(&self, dir: &Path) -> Result<()>;
    fn download(
        &self,
        release: &Release,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf>;
}

#[cfg(any(test, target_os = "linux"))]
pub(super) fn available_bytes(meminfo: &str) -> Result<u64> {
    let line = meminfo
        .lines()
        .find_map(|s| s.strip_prefix("MemAvailable:"))
        .context("missing MemAvailable")?;
    let mut fields = line.split_whitespace();
    let kib = fields.next().context("missing KiB")?.parse::<u64>()?;
    ensure!(
        fields.next() == Some("kB") && fields.next().is_none(),
        "invalid MemAvailable"
    );
    kib.checked_mul(1024).context("invalid memory size")
}

/// Roll back exactly the directories and mounts created by this attempt.
/// Never recursively delete a mountpoint or touch pre-existing directories.
struct Transaction<'a> {
    ops: &'a dyn MountOps,
    created: Vec<(PathBuf, bool)>,
}

impl Transaction<'_> {
    fn create(&mut self, path: &Path) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(path).context(MountError::System)?;
        self.created.push((path.to_owned(), false));
        Ok(())
    }

    fn attach(&mut self, target: &Path, mount: impl FnOnce() -> Result<()>) -> Result<()> {
        self.create(target)?;
        mount().context(MountError::System)?;
        self.created.last_mut().expect("just created").1 = true;
        Ok(())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        for (dir, mounted) in self.created.iter().rev() {
            if *mounted {
                let _ = self.ops.unmount(dir);
            }
            let _ = fs::remove_dir(dir);
        }
    }
}

impl BootDisk {
    pub(super) fn prepare(
        &self,
        ops: &dyn MountOps,
        tools: &[String],
        delivery: Delivery,
        token: Option<&Secret>,
        mut progress: impl FnMut(&str),
    ) -> Result<()> {
        ensure!(self.present(), MountError::Media);
        self.layout(tools, delivery).context(MountError::Invalid)?;
        let ids = std::iter::once("worker").chain(
            TOOLS
                .into_iter()
                .filter(|id| tools.iter().any(|tool| tool == id)),
        );
        let items: Vec<_> = ids
            .map(|id| self.release.component(id))
            .collect::<Result<_>>()
            .context(MountError::Invalid)?;
        ensure!(
            items.iter().all(|c| c.bytes.is_multiple_of(512)),
            MountError::Invalid
        );
        let mut tx = Transaction {
            ops,
            created: Vec::new(),
        };
        let root = self.drive.state.join("bundles");
        tx.create(&root)?;
        let cache = self.drive.state.join(".bundle-cache");
        if delivery == Delivery::Download || self.mode == BootMode::Ram {
            // At most five signed components, strictly below 2 GiB each.
            // Keep the 1 GiB host and 4 GiB first worker reserve.
            let bytes = items
                .iter()
                .map(|c| c.bytes.next_multiple_of(4096))
                .sum::<u64>()
                + 1024 * 1024;
            ensure!(
                ops.available().context(MountError::System)? >= bytes + (5 << 30),
                MountError::Memory
            );
            tx.attach(&cache, || ops.tmpfs(&cache, bytes))?;
        }

        // Verify every signed extent before mounting the first one. Each loop
        // device gets the same open file, never a path looked up a second time.
        let mut files = Vec::with_capacity(items.len());
        for item in items {
            ensure!(self.present(), MountError::Media);
            let id = item.id.as_str();
            let action = match (delivery, self.mode) {
                (Delivery::Download, _) => "Downloading",
                (_, BootMode::Ram) => "Copying",
                _ => "Checking",
            };
            progress(&format!("{action} {id}"));
            let mut last = 0;
            let mut report = |done: u64| {
                let bucket = done * 10 / item.bytes;
                if bucket > last {
                    last = bucket;
                    progress(&format!("{action} {id} · {}%", bucket * 10));
                }
            };
            let file = match delivery {
                Delivery::Preload => self.preloaded(item, &cache, &mut report)?,
                Delivery::Download => {
                    let dir = tempfile::tempdir_in(&cache).context(MountError::System)?;
                    let path = ops.download(&self.release, id, dir.path(), token, &mut report)?;
                    self.release
                        .open_verified(id, &path, |_| {})
                        .context(MountError::Invalid)?
                }
            };
            files.push((item, file));
        }

        for (item, file) in files {
            let mountpoint = root.join(&item.id);
            tx.attach(&mountpoint, || ops.squashfs(&mountpoint, &file, item.bytes))?;
        }
        ensure!(self.present(), MountError::Media);
        tx.created.clear();
        Ok(())
    }

    fn preloaded(
        &self,
        item: &Component,
        cache: &Path,
        report: &mut dyn FnMut(u64),
    ) -> Result<File> {
        let mut source = self
            .drive
            .partition(&label(&item.id), false)
            .context(MountError::Media)?;
        let mut file = if self.mode == BootMode::Ram {
            let mut ram = tempfile::tempfile_in(cache).context(MountError::System)?;
            item.copy_verified(source, &mut ram, report)
                .map_err(|error| transfer_error(error, self.present()))?;
            ram
        } else {
            item.copy_verified(&mut source, io::sink(), report)
                .map_err(|error| transfer_error(error, self.present()))?;
            source
        };
        file.rewind().context(MountError::System)?;
        Ok(file)
    }
}
