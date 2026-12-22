use super::{Candidate, Device, Geometry, eligible, transfer, usage};
use anyhow::{Context, Result, ensure};
use linux_raw_sys::ioctl::{BLKGETDISKSEQ, BLKGETSIZE64, BLKROGET, BLKSSZGET};
use std::{
    ffi::CString,
    fs::{self, File},
    io::{self, Error},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
    process::{Command, Output},
};

const COLUMNS: &str = "NAME,KNAME,PKNAME,TYPE,TRAN,RM,RO,SERIAL,MODEL,SIZE,START,LOG-SEC,MAJ:MIN,MOUNTPOINTS,FSTYPE,LABEL,UUID,PTUUID,PARTUUID";

// These bindings are fixed when the binary is built. Unit tests replace only
// the hardware-facing operations, so real opens, flags, locks, descriptor
// lifetimes, read-back and cleanup can be exercised on private regular files.
#[derive(Clone)]
struct Paths {
    dev: PathBuf,
    proc: PathBuf,
    class: PathBuf,
    devices: PathBuf,
    efivars: PathBuf,
}

struct Api {
    paths: fn() -> Paths,
    output: fn(&mut Command) -> io::Result<Output>,
    mounted_on: fn(&Path) -> Result<String>,
    unmount: unsafe extern "C" fn(*const libc::c_char, libc::c_int) -> libc::c_int,
    block_number: fn(&File) -> io::Result<Option<libc::dev_t>>,
    control: unsafe fn(libc::c_int, u32, *mut libc::c_void) -> libc::c_int,
}

const SYSTEM: Api = Api {
    paths: || Paths {
        dev: "/dev".into(),
        proc: "/proc".into(),
        class: "/sys/class/block".into(),
        devices: "/sys/devices".into(),
        efivars: "/sys/firmware/efi/efivars".into(),
    },
    output: Command::output,
    mounted_on: |path| {
        ensure!(path.canonicalize()? == path, "volume changed");
        owner(path)
    },
    unmount: libc::umount2,
    block_number: |file| {
        let meta = file.metadata()?;
        Ok(meta.file_type().is_block_device().then_some(meta.rdev()))
    },
    // SAFETY: inspect_handle pairs each request with the corresponding
    // writable Linux UAPI output buffer.
    control: |fd, request, buffer| unsafe { libc::ioctl(fd, request as _, buffer) },
};

#[cfg(not(test))]
use SYSTEM as API;
#[cfg(test)]
use tests::FIXTURE as API;

fn number(dev: libc::dev_t) -> String {
    format!("{}:{}", libc::major(dev), libc::minor(dev))
}

fn owner(path: &Path) -> Result<String> {
    let meta = fs::metadata(path)?;
    Ok(backing_device(
        meta.dev(),
        meta.file_type().is_block_device().then_some(meta.rdev()),
    ))
}

// For a swap partition use the represented device. For a swap file use
// the containing filesystem, exactly as with the installer and its inputs.
fn backing_device(filesystem: libc::dev_t, block: Option<libc::dev_t>) -> String {
    number(block.unwrap_or(filesystem))
}

fn inventory(exclude: &[PathBuf]) -> Result<Vec<Candidate>> {
    let protected = exclude.iter().map(|p| owner(p)).collect::<Result<_>>()?;
    let paths = (API.paths)();
    let result = (API.output)(
        Command::new("/usr/bin/lsblk")
            .args(["--json", "--bytes", "--tree", "--output", COLUMNS])
            .env_clear()
            .env("LC_ALL", "C"),
    )
    .context("could not run /usr/bin/lsblk")?;
    ensure!(
        result.status.success(),
        "lsblk could not identify the mounted devices"
    );
    let mut usage = usage(
        &fs::read_to_string(paths.proc.join("self/mountinfo"))?,
        &fs::read_to_string(paths.proc.join("swaps"))?,
        protected,
        owner,
    )?;
    usage.boot = super::boot::Boot::load(
        &paths.efivars,
        &fs::read_to_string(paths.proc.join("cmdline"))?,
    )
    .context("could not identify the active boot medium")?;
    eligible(&result.stdout, &usage, &paths.class, &paths.devices)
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
    ensure!((API.mounted_on)(mount)? == expected, "volume changed");
    let path = CString::new(mount.as_os_str().as_bytes())?;
    // SAFETY: NUL-terminated mount path from the latest validated inventory.
    // No force, deferred teardown or symlink traversal of the final component.
    if unsafe { (API.unmount)(path.as_ptr(), libc::UMOUNT_NOFOLLOW) } != 0 {
        return Err(Error::last_os_error())
            .context("USB volume busy. Close all files on the drive");
    }
    Ok(())
}

fn inspect_handle(raw: &File) -> Result<Geometry> {
    let dev = (API.block_number)(raw)?.context("USB node changed")?;
    // Linux UAPI include/uapi/linux/fs.h. Use the architecture-specific
    // ioctl encodings with their exact output types.
    let mut size: u64 = 0;
    let mut sequence: u64 = 0;
    let mut sector: libc::c_int = 0;
    let mut readonly: libc::c_int = 1;
    let fd = raw.as_raw_fd();
    // SAFETY: ioctl argument sizes match the referenced writable outputs.
    let ok = unsafe {
        (API.control)(fd, BLKGETSIZE64, (&raw mut size).cast()) == 0
            && (API.control)(fd, BLKGETDISKSEQ, (&raw mut sequence).cast()) == 0
            && (API.control)(fd, BLKSSZGET, (&raw mut sector).cast()) == 0
            && (API.control)(fd, BLKROGET, (&raw mut readonly).cast()) == 0
    };
    if !ok {
        return Err(Error::last_os_error()).context("could not verify the opened USB device");
    }
    Ok(Geometry {
        number: number(dev),
        bytes: size,
        sequence,
        sector,
        readonly: readonly != 0,
    })
}

fn lock(target: &Candidate) -> Result<(File, File)> {
    let raw_path = (API.paths)().dev.join(&target.disk.kname);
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
mod tests;
