use super::{Candidate, Device, Geometry, eligible, transfer, usage};
use anyhow::{Context, Result, ensure};
use linux_raw_sys::ioctl::{BLKGETDISKSEQ, BLKGETSIZE64, BLKROGET, BLKSSZGET};
use std::{
    ffi::CString,
    fs::{self, File},
    io::Error,
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    process::Command,
};

const COLUMNS: &str = "NAME,KNAME,PKNAME,TYPE,TRAN,RM,RO,SERIAL,MODEL,SIZE,START,LOG-SEC,MAJ:MIN,MOUNTPOINTS,FSTYPE,LABEL,UUID,PTUUID,PARTUUID";

fn number(dev: libc::dev_t) -> String {
    format!("{}:{}", libc::major(dev), libc::minor(dev))
}

fn owner(path: &Path) -> Result<String> {
    let meta = fs::metadata(path)?;
    Ok(number(if meta.file_type().is_block_device() {
        meta.rdev()
    } else {
        meta.dev()
    }))
}

fn inventory(exclude: &[PathBuf]) -> Result<Vec<Candidate>> {
    let protected = exclude.iter().map(|p| owner(p)).collect::<Result<_>>()?;
    let result = Command::new("/usr/bin/lsblk")
        .args(["--json", "--bytes", "--tree", "--output", COLUMNS])
        .env_clear()
        .env("LC_ALL", "C")
        .output()
        .context("could not run /usr/bin/lsblk")?;
    ensure!(
        result.status.success(),
        "lsblk could not identify the mounted devices"
    );
    let mut usage = usage(
        &fs::read_to_string("/proc/self/mountinfo")?,
        &fs::read_to_string("/proc/swaps")?,
        protected,
        owner,
    )?;
    usage.boot = super::boot::Boot::load(
        Path::new("/sys/firmware/efi/efivars"),
        &fs::read_to_string("/proc/cmdline")?,
    )
    .context("could not identify the active boot medium")?;
    eligible(
        &result.stdout,
        &usage,
        Path::new("/sys/class/block"),
        Path::new("/sys/devices"),
    )
}

pub(crate) fn discover(exclude: &[PathBuf]) -> Result<Vec<Device>> {
    inventory(exclude)?.iter().map(Candidate::device).collect()
}

fn find(device: &Device, exclude: &[PathBuf]) -> Result<Candidate> {
    let inventory = inventory(exclude)?;
    let choices = inventory
        .iter()
        .map(Candidate::device)
        .collect::<Result<Vec<_>>>()?;
    crate::confirm(device, &device.confirmation(), &choices)?;
    inventory
        .into_iter()
        .zip(choices)
        .find_map(|(candidate, actual)| (device == &actual).then_some(candidate))
        .context("USB device changed")
}

fn unmount(mount: &Path, expected: &str) -> Result<()> {
    ensure!(
        mount.canonicalize()? == mount && owner(mount)? == expected,
        "volume changed"
    );
    let path = CString::new(mount.as_os_str().as_bytes())?;
    // SAFETY: NUL-terminated mount path from the latest validated inventory.
    // No force, deferred teardown or symlink traversal of the final component.
    if unsafe { libc::umount2(path.as_ptr(), libc::UMOUNT_NOFOLLOW) } != 0 {
        return Err(Error::last_os_error())
            .context("USB volume busy. Close all files on the drive");
    }
    Ok(())
}

fn inspect_handle(raw: &File) -> Result<Geometry> {
    let meta = raw.metadata()?;
    ensure!(meta.file_type().is_block_device(), "USB node changed");
    // Linux UAPI include/uapi/linux/fs.h. Use the architecture-specific
    // ioctl encodings with their exact output types.
    let mut size: u64 = 0;
    let mut sequence: u64 = 0;
    let mut sector: libc::c_int = 0;
    let mut readonly: libc::c_int = 1;
    let fd = raw.as_raw_fd();
    // SAFETY: ioctl argument sizes match the referenced writable outputs.
    let ok = unsafe {
        libc::ioctl(fd, BLKGETSIZE64 as _, &mut size) == 0
            && libc::ioctl(fd, BLKGETDISKSEQ as _, &mut sequence) == 0
            && libc::ioctl(fd, BLKSSZGET as _, &mut sector) == 0
            && libc::ioctl(fd, BLKROGET as _, &mut readonly) == 0
    };
    if !ok {
        return Err(Error::last_os_error()).context("could not verify the opened USB device");
    }
    Ok(Geometry {
        number: number(meta.rdev()),
        bytes: size,
        sequence,
        sector,
        readonly: readonly != 0,
    })
}

fn lock(target: &Candidate) -> Result<(File, File)> {
    let raw_path = Path::new("/dev").join(&target.disk.kname);
    let raw = File::options()
        .read(true)
        .write(true)
        // The aligned media writer supports direct I/O. Read-back must
        // exercise the device instead of being satisfied by the page cache.
        .custom_flags(libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_DIRECT)
        .open(raw_path)
        .context("could not open the USB drive exclusively")?;
    // SAFETY: live file descriptor. This additional lock coordinates with udev.
    if unsafe { libc::flock(raw.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(Error::last_os_error()).context("another process holds the USB drive");
    }
    // Pin the exact SCSI object now. Looking up its name after the write could
    // target an unrelated replacement following a physical disconnect.
    let eject = File::options()
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(target.sysfs.join("device/delete"))
        .context("cannot safely eject this USB drive")?;
    Ok((raw, eject))
}

pub(crate) fn operate(
    device: &Device,
    exclude: &[PathBuf],
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    transfer(
        device,
        |expected| find(expected, exclude),
        unmount,
        lock,
        inspect_handle,
        write,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_inventory_applies_the_same_policy_as_setup() {
        let choices = crate::discover().expect("read-only Linux inventory");
        assert_eq!(choices, crate::unique(&choices));
    }

    #[test]
    fn regular_files_and_nonmatching_mounts_are_rejected_before_kernel_actions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        assert_eq!(
            owner(&path).unwrap(),
            number(path.metadata().unwrap().dev())
        );
        assert!(unmount(&path, "never-a-device-number").is_err());
        assert!(inspect_handle(&tempfile::tempfile().unwrap()).is_err());
        let missing = path.join("absent-source");
        assert!(discover(&[missing]).is_err());
    }
}
