//! Linux-only operations. Resolve a loop device using the already verified file
//! descriptor, avoiding a second open of a hot-pluggable partition by name.
use crate::mounts::{MountError, MountOps, available_bytes, transfer_error};
use anyhow::{Result, ensure};
use linux_raw_sys::{ioctl::BLKGETDISKSEQ, loop_device::*};
use runfob_core::Secret;
use runfob_release::{Release, is_network_error};
use rustix::mount::{MountFlags as Flags, UnmountFlags, mount, unmount};
use std::{
    ffi::CString,
    fs::{self, File},
    io,
    os::{
        fd::AsRawFd,
        unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};

pub(super) fn check_root(dir: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    ensure!(
        meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
        "unsafe boot state directory"
    );
    Ok(())
}

pub(super) fn check_handle(file: &File, seq: u64, dev: &str) -> Result<()> {
    let meta = file.metadata()?;
    let id = meta.rdev();
    ensure!(
        meta.file_type().is_block_device()
            && format!("{}:{}", libc::major(id), libc::minor(id)) == dev,
        "unexpected block device"
    );
    let mut actual = 0u64;
    // SAFETY: BLKGETDISKSEQ writes one u64 to our live variable. On a
    // partition it reports the parent disk's sequence number.
    // https://github.com/torvalds/linux/blob/v6.12/block/ioctl.c
    let result = unsafe { libc::ioctl(file.as_raw_fd(), BLKGETDISKSEQ as _, &mut actual) };
    checked(result)?;
    ensure!(actual == seq, "boot drive was replaced");
    Ok(())
}

fn checked(result: i32) -> io::Result<i32> {
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

fn loop_config_for(file: &File, bytes: u64) -> loop_config {
    // SAFETY: Linux's loop_config contains integers and byte arrays only.
    // The UAPI requires all unused fields and reserved bytes to be zero.
    let mut config: loop_config = unsafe { std::mem::zeroed() };
    config.fd = file.as_raw_fd() as u32;
    config.info.lo_sizelimit = bytes;
    config.info.lo_flags = LO_FLAGS_READ_ONLY as u32 | LO_FLAGS_AUTOCLEAR as u32;
    config
}

pub(super) struct Live;
impl MountOps for Live {
    fn available(&self) -> Result<u64> {
        available_bytes(&fs::read_to_string("/proc/meminfo")?)
    }

    fn tmpfs(&self, dir: &Path, bytes: u64) -> Result<()> {
        let options = CString::new(format!("mode=0700,noswap,size={bytes}"))?;
        mount(
            "tmpfs",
            dir,
            "tmpfs",
            Flags::NODEV | Flags::NOSUID | Flags::NOEXEC,
            options.as_c_str(),
        )?;
        Ok(())
    }

    fn squashfs(&self, dir: &Path, source: &File, bytes: u64) -> Result<()> {
        let mut open = File::options();
        open.read(true).write(true).custom_flags(libc::O_NOFOLLOW);
        let control = open.open("/dev/loop-control")?;
        // SAFETY: LOOP_CTL_GET_FREE takes no argument and returns an index.
        let number = checked(unsafe { libc::ioctl(control.as_raw_fd(), LOOP_CTL_GET_FREE as _) })?;
        let path = format!("/dev/loop{number}");
        let device = open.open(&path)?;
        let config = loop_config_for(source, bytes);
        // SAFETY: the kernel copies a complete loop_config. Both descriptors
        // stay open until the mount has taken its own reference. A competing
        // claim fails atomically and never detaches someone else's device.
        checked(unsafe { libc::ioctl(device.as_raw_fd(), LOOP_CONFIGURE as _, &config) })?;
        mount(
            path.as_str(),
            dir,
            "squashfs",
            Flags::RDONLY | Flags::NODEV | Flags::NOSUID,
            None,
        )?;
        Ok(())
    }

    fn unmount(&self, dir: &Path) -> Result<()> {
        unmount(dir, UnmountFlags::DETACH)?;
        Ok(())
    }

    fn download(
        &self,
        release: &Release,
        id: &str,
        dir: &Path,
        token: Option<&Secret>,
        progress: &mut dyn FnMut(u64),
    ) -> Result<PathBuf> {
        release.download(id, dir, token, progress).map_err(|error| {
            if is_network_error(&error) {
                error.context(MountError::Network)
            } else {
                transfer_error(error, true)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runfob_release::fixtures;

    #[test]
    fn loop_config_is_bounded_read_only_and_automatically_released() -> Result<()> {
        let file = tempfile::tempfile()?;
        let config = loop_config_for(&file, 1024);
        assert_eq!(config.fd, file.as_raw_fd() as u32);
        assert_eq!(config.info.lo_offset, 0);
        assert_eq!(config.info.lo_sizelimit, 1024);
        assert_eq!(
            config.info.lo_flags,
            LO_FLAGS_READ_ONLY as u32 | LO_FLAGS_AUTOCLEAR as u32
        );
        assert_eq!(config.__reserved, [0; 8]);
        assert!(check_handle(&file, 1, "0:0").is_err());
        assert_eq!(checked(3)?, 3);
        assert!(checked(-1).is_err());
        Ok(())
    }

    #[test]
    fn private_download_cache_never_confuses_tampering_with_network_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let release = fixtures::release(&[0x41; 512]);
        let path = dir.path().join("worker.squashfs");
        fs::write(&path, [0x41; 512])?;
        assert_eq!(
            Live.download(&release, "worker", dir.path(), None, &mut |_| {})?,
            path
        );
        fs::write(&path, [0x62; 512])?;
        let err = Live
            .download(&release, "worker", dir.path(), None, &mut |_| {})
            .unwrap_err();
        assert_eq!(err.downcast_ref::<MountError>(), Some(&MountError::Invalid));
        Ok(())
    }
}
