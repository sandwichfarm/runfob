//! Only a booted Linux host can acquire a BootDisk. Keep workspace builds
//! portable for the setup platforms and exercise shared policy with fixtures.
use crate::mounts::MountOps;
use anyhow::{Result, bail};
use runfob_core::Secret;
use runfob_release::Release;
use std::{
    fs::File,
    path::{Path, PathBuf},
};

pub(super) struct Live;
pub(super) const LIVE: Live = Live;
pub(super) fn check_root(_: &Path) -> Result<()> {
    bail!("USB host operations require Linux")
}
pub(super) fn check_handle(_: &File, _: u64, _: &str) -> Result<()> {
    bail!("USB host operations require Linux")
}
impl MountOps for Live {
    fn available(&self) -> Result<u64> {
        bail!("USB host operations require Linux")
    }
    fn tmpfs(&self, _: &Path, _: u64) -> Result<()> {
        bail!("USB host operations require Linux")
    }
    fn squashfs(&self, _: &Path, _: &File, _: u64) -> Result<()> {
        bail!("USB host operations require Linux")
    }
    fn unmount(&self, _: &Path) -> Result<()> {
        bail!("USB host operations require Linux")
    }
    fn download(
        &self,
        _: &Release,
        _: &str,
        _: &Path,
        _: Option<&Secret>,
        _: &mut dyn FnMut(u64),
    ) -> Result<PathBuf> {
        bail!("USB host operations require Linux")
    }
}
