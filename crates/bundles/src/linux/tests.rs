//! Exercise the Linux driver using temporary regular files and a per-test
//! record of kernel calls. Tests never need devices or mount privileges.
use super::*;
use runfob_release::fixtures;
use std::{
    cell::{Cell, RefCell},
    ffi::CStr,
    os::{fd::RawFd, unix::fs::symlink},
};

thread_local! {
    static TRACE: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static FAULT: Cell<Option<&'static str>> = const { Cell::new(None) };
}

fn simulate(fault: Option<&'static str>) {
    FAULT.set(fault);
    TRACE.with_borrow_mut(Vec::clear);
}

fn event(operation: &'static str) -> bool {
    TRACE.with_borrow_mut(|calls| calls.push(operation));
    FAULT.get() == Some(operation)
}

fn trace(expected: &[&str]) {
    TRACE.with_borrow(|calls| assert_eq!(calls.as_slice(), expected));
}

fn expect_file(fd: RawFd, name: &str) {
    let path = fs::read_link(format!("/proc/self/fd/{fd}")).unwrap();
    assert!(path.is_file());
    assert_eq!(path.file_name().unwrap(), name);
}

// The two typed arguments avoid pointer casts in this test implementation
// of the variadic libc interface.
pub(super) trait Argument {
    fn invoke(self, fd: RawFd, op: u64) -> i32;
}

impl Argument for &mut u64 {
    fn invoke(self, fd: RawFd, op: u64) -> i32 {
        assert_eq!(op, u64::from(BLKGETDISKSEQ));
        expect_file(fd, "partition");
        if event("diskseq") {
            return -1;
        }
        *self = 72;
        0
    }
}

impl Argument for &loop_config {
    fn invoke(self, fd: RawFd, op: u64) -> i32 {
        assert_eq!(op, u64::from(LOOP_CONFIGURE));
        expect_file(fd, "loop7");
        expect_file(self.fd as RawFd, "verified");
        assert_eq!(self.info.lo_sizelimit, 131072);
        assert_eq!(
            self.info.lo_flags,
            LO_FLAGS_READ_ONLY as u32 | LO_FLAGS_AUTOCLEAR as u32
        );
        if event("configure") { -1 } else { 0 }
    }
}

pub(super) unsafe fn ioctl(fd: RawFd, op: u64, arg: impl Argument) -> i32 {
    arg.invoke(fd, op)
}

pub(super) unsafe fn control_ioctl(fd: RawFd, op: u64) -> i32 {
    assert_eq!(op, u64::from(LOOP_CTL_GET_FREE));
    expect_file(fd, "loop-control");
    if event("allocate") { -1 } else { 7 }
}

pub(super) fn mount(
    source: impl AsRef<Path>,
    target: &Path,
    filesystem: &str,
    flags: Flags,
    data: Option<&CStr>,
) -> rustix::io::Result<()> {
    let operation = match filesystem {
        "tmpfs" => {
            assert_eq!(source.as_ref(), Path::new("tmpfs"));
            assert!(target.ends_with("cache"));
            assert_eq!(flags, Flags::NODEV | Flags::NOSUID | Flags::NOEXEC);
            assert_eq!(data, Some(c"mode=0700,noswap,size=1048576"));
            "tmpfs"
        }
        "squashfs" => {
            assert!(target.ends_with("worker"));
            assert_eq!(source.as_ref(), target.with_file_name("loop7"));
            assert_eq!(flags, Flags::RDONLY | Flags::NODEV | Flags::NOSUID);
            assert!(data.is_none());
            "squashfs"
        }
        _ => panic!("unexpected filesystem"),
    };
    if event(operation) {
        return Err(rustix::io::Errno::ACCESS);
    }
    Ok(())
}

pub(super) fn unmount(target: &Path, flags: UnmountFlags) -> rustix::io::Result<()> {
    assert!(target.ends_with("worker") || target.ends_with("cache"));
    assert_eq!(flags, UnmountFlags::DETACH);
    if event("detach") {
        return Err(rustix::io::Errno::BUSY);
    }
    Ok(())
}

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
        LIVE.download(&release, "worker", dir.path(), None, &mut |_| {})?,
        path
    );
    fs::write(&path, [0x62; 512])?;
    let err = LIVE
        .download(&release, "worker", dir.path(), None, &mut |_| {})
        .unwrap_err();
    assert_eq!(err.downcast_ref::<MountError>(), Some(&MountError::Invalid));
    Ok(())
}

#[test]
fn rejects_symlinked_state_and_checks_memory_units() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // Linux procfs is a root-owned, read-only-to-users directory.
    check_root(Path::new("/proc"))?;
    let alias = dir.path().join("alias");
    symlink("/proc", &alias)?;
    assert!(check_root(&alias).is_err());
    let bytes = LIVE.available()?;
    assert!(bytes.is_multiple_of(1024));
    Ok(())
}

#[test]
fn checks_partition_device_number_and_sequence_on_the_open_handle() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = File::create(dir.path().join("partition"))?;
    let id = Some(libc::makedev(8, 17));
    simulate(None);
    assert!(verify_disk(&file, 72, "8:18", id).is_err());
    trace(&[]);
    verify_disk(&file, 72, "8:17", id)?;
    assert!(verify_disk(&file, 73, "8:17", id).is_err());
    trace(&["diskseq", "diskseq"]);
    simulate(Some("diskseq"));
    assert!(verify_disk(&file, 72, "8:17", id).is_err());
    trace(&["diskseq"]);
    Ok(())
}

#[test]
fn stages_private_non_swappable_ram_and_rolls_back_by_detaching() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let cache = dir.path().join("cache");
    fs::create_dir(&cache)?;
    simulate(None);
    LIVE.tmpfs(&cache, 1024 * 1024)?;
    LIVE.unmount(&cache)?;
    trace(&["tmpfs", "detach"]);
    simulate(Some("tmpfs"));
    assert!(LIVE.tmpfs(&cache, 1024 * 1024).is_err());
    simulate(Some("detach"));
    assert!(LIVE.unmount(&cache).is_err());
    Ok(())
}

#[test]
fn attaches_only_the_verified_file_and_never_uses_an_unconfigured_loop() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let dev = dir.path();
    let live = Live(dev.to_str().unwrap());
    let control = dev.join("loop-control");
    let device = dev.join("loop7");
    let source = dev.join("verified");
    let worker = dev.join("worker");
    fs::create_dir(&worker)?;
    File::create(&source)?.set_len(131072)?;
    let file = File::open(&source)?;
    File::create(&control)?;
    File::create(&device)?;
    simulate(None);
    live.squashfs(&worker, &file, 131072)?;
    live.unmount(&worker)?;
    trace(&["allocate", "configure", "squashfs", "detach"]);
    let order = ["allocate", "configure", "squashfs"];
    for (index, fault) in order.iter().enumerate() {
        simulate(Some(fault));
        assert!(live.squashfs(&worker, &file, 131072).is_err());
        trace(&order[..=index]);
    }
    // A symlink substituted for either loop node must fail before use.
    fs::remove_file(&device)?;
    symlink(&source, &device)?;
    simulate(None);
    assert!(live.squashfs(&worker, &file, 131072).is_err());
    trace(&["allocate"]);
    fs::remove_file(&control)?;
    symlink(&source, &control)?;
    simulate(None);
    assert!(live.squashfs(&worker, &file, 131072).is_err());
    trace(&[]);
    Ok(())
}

#[test]
fn keeps_transport_failures_distinct_from_corrupt_cache_entries() {
    let err = download_error(fixtures::network_error().context("downloading worker"));
    assert_eq!(err.downcast_ref::<MountError>(), Some(&MountError::Network));
}
