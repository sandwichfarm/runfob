//! End-to-end Linux acquisition against an ordinary, isolated temporary tree.
//! No test runs lsblk, touches a device node or requests a kernel unmount.
use super::*;
use crate::linux::tests::{Fixture, MOUNTS, SWAPS};
use std::{
    cell::RefCell,
    ffi::{CStr, OsStr},
    io::{Read, Seek, Write},
    os::unix::{fs::symlink, process::ExitStatusExt},
    process::ExitStatus,
};

const MOUNT: &str = "/run/media/sam/My USB";
const CAPACITY: u64 = 32 * 1024 * 1024;

struct Host {
    tree: Fixture,
    paths: Paths,
    lsblk_failed: bool,
    unmount_failed: bool,
    rescan_stale: bool,
    failed_ioctl: Option<u32>,
    sequence: u64,
    unmounts: usize,
    controls: Vec<u32>,
}

impl Host {
    fn new() -> Self {
        let tree = Fixture::new();
        let base = tree.devices.parent().unwrap();
        let paths = Paths {
            dev: base.join("dev"),
            proc: base.join("proc"),
            class: tree.class.clone(),
            devices: tree.devices.clone(),
            efivars: base.join("efi"),
        };
        fs::create_dir_all(paths.proc.join("self")).unwrap();
        fs::write(paths.proc.join("self/mountinfo"), MOUNTS).unwrap();
        fs::write(paths.proc.join("swaps"), SWAPS).unwrap();
        fs::write(paths.proc.join("cmdline"), "quiet root=/dev/vda1").unwrap();
        fs::create_dir(&paths.dev).unwrap();
        File::create_new(paths.dev.join("sdb"))
            .unwrap()
            .set_len(CAPACITY)
            .unwrap();
        fs::create_dir(tree.disk.join("device")).unwrap();
        File::create_new(tree.disk.join("device/delete")).unwrap();
        Self {
            tree,
            paths,
            lsblk_failed: false,
            unmount_failed: false,
            rescan_stale: false,
            failed_ioctl: None,
            sequence: 76,
            unmounts: 0,
            controls: vec![],
        }
    }

    fn release_mount(&mut self) -> libc::c_int {
        self.unmounts += 1;
        if self.unmount_failed {
            return -1;
        }
        if !self.rescan_stale {
            self.tree.json["blockdevices"][0]["children"][0]["mountpoints"] = serde_json::json!([]);
            if fs::write(self.paths.proc.join("self/mountinfo"), "").is_err() {
                return -1;
            }
        }
        0
    }

    fn eject_path(&self) -> PathBuf {
        self.tree.disk.join("device/delete")
    }
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::new());
}

fn output(command: &mut Command) -> io::Result<Output> {
    assert_eq!(command.get_program(), OsStr::new("/usr/bin/lsblk"));
    let expected = ["--json", "--bytes", "--tree", "--output", COLUMNS];
    assert!(command.get_args().eq(expected.map(OsStr::new)));
    assert!(
        command
            .get_envs()
            .eq([(OsStr::new("LC_ALL"), Some(OsStr::new("C")))])
    );
    HOST.with_borrow(|h| {
        Ok(Output {
            status: ExitStatus::from_raw(if h.lsblk_failed { 256 } else { 0 }),
            stdout: serde_json::to_vec(&h.tree.json).unwrap(),
            stderr: vec![],
        })
    })
}

unsafe extern "C" fn detach(path: *const libc::c_char, flags: libc::c_int) -> libc::c_int {
    // SAFETY: unmount passes a live NUL-terminated CString.
    if flags != libc::UMOUNT_NOFOLLOW
        || unsafe { CStr::from_ptr(path) }.to_bytes() != MOUNT.as_bytes()
    {
        return -1;
    }
    HOST.with_borrow_mut(Host::release_mount)
}

fn block_number(file: &File) -> io::Result<Option<libc::dev_t>> {
    let path = HOST.with_borrow(|h| h.paths.dev.join("sdb"));
    let fixture = fs::metadata(path)?;
    let handle = file.metadata()?;
    if (fixture.dev(), fixture.ino()) == (handle.dev(), handle.ino()) {
        assert!(handle.is_file());
        Ok(Some(libc::makedev(8, 16)))
    } else {
        (SYSTEM.block_number)(file)
    }
}

unsafe fn control(fd: libc::c_int, request: u32, buffer: *mut libc::c_void) -> libc::c_int {
    HOST.with_borrow_mut(|h| {
        h.controls.push(request);
        if h.failed_ioctl == Some(request) {
            // SAFETY: run the real query against this fixture's regular file.
            // The kernel declines block ioctls and supplies a genuine errno.
            return unsafe { (SYSTEM.control)(fd, request, buffer) };
        }
        // SAFETY: inspect_handle supplies an aligned output matching each
        // request. The simulated descriptor stays open throughout these calls.
        unsafe {
            match request {
                BLKGETSIZE64 => *buffer.cast::<u64>() = CAPACITY,
                BLKGETDISKSEQ => *buffer.cast::<u64>() = h.sequence,
                BLKSSZGET => *buffer.cast::<libc::c_int>() = 512,
                BLKROGET => *buffer.cast::<libc::c_int>() = 0,
                _ => panic!("unexpected ioctl"),
            }
        }
        0
    })
}

pub(super) const FIXTURE: Api = Api {
    paths: || HOST.with_borrow(|h| h.paths.clone()),
    output,
    mounted_on: |mount| {
        if mount == Path::new(MOUNT) {
            Ok("8:17".into())
        } else {
            (SYSTEM.mounted_on)(mount)
        }
    },
    unmount: detach,
    block_number,
    control,
};

fn selected() -> Device {
    // Keep host mount numbers independent of the fixture. The test binary
    // itself may live on a real filesystem numbered 8:16 or 8:17.
    let mut choices = discover(&[]).unwrap();
    assert_eq!(choices.len(), 1);
    choices.pop().unwrap()
}

#[test]
fn read_only_inventory_applies_the_same_policy_as_setup() {
    let public = crate::discover().unwrap();
    let candidates = discover(&crate::exclusions().unwrap()).unwrap();
    assert_eq!(public, crate::unique(&candidates));
}

#[test]
fn check_system_roots_and_device_ownership_without_hardware() {
    let roots = (SYSTEM.paths)();
    assert_eq!(roots.dev, Path::new("/dev"));
    assert_eq!(roots.proc, Path::new("/proc"));
    assert_eq!(roots.class, Path::new("/sys/class/block"));
    assert_eq!(roots.devices, Path::new("/sys/devices"));
    assert_eq!(roots.efivars, Path::new("/sys/firmware/efi/efivars"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    assert_eq!(
        owner(&path).unwrap(),
        number(path.metadata().unwrap().dev())
    );
    assert_eq!(
        backing_device(libc::makedev(254, 1), Some(libc::makedev(8, 17))),
        "8:17"
    );
    assert_eq!(backing_device(libc::makedev(254, 1), None), "254:1");
    assert!(unmount(&path, "never-a-device-number").is_err());
    let alias = path.join("link");
    symlink(&path, &alias).unwrap();
    assert!(unmount(&alias, &owner(&path).unwrap()).is_err());
    assert!(inspect_handle(&tempfile::tempfile().unwrap()).is_err());
    assert!(discover(&[path.join("absent-source")]).is_err());
    HOST.with_borrow(|h| assert_eq!(h.unmounts, 0));
}

#[test]
fn inventory_must_be_complete_and_still_match_when_selected() {
    let mut device = selected();
    device.id.push('0');
    assert!(find(&device, &[]).is_err());
    HOST.with_borrow_mut(|h| h.lsblk_failed = true);
    assert!(discover(&[]).unwrap_err().to_string().contains("lsblk"));
    HOST.with_borrow_mut(|h| {
        h.lsblk_failed = false;
        fs::write(h.paths.proc.join("swaps"), "invalid").unwrap();
    });
    assert!(discover(&[]).unwrap_err().to_string().contains("swap"));
}

#[test]
fn full_transaction_holds_the_lock_and_pins_ejection_until_verification() {
    let device = selected();
    let raw = (FIXTURE.paths)().dev.join("sdb");
    let eject = HOST.with_borrow(Host::eject_path);
    let original = eject.with_file_name("original-delete");
    let other = File::open(raw).unwrap();
    let mut written = false;
    (crate::SYSTEM.acquire)(&device, &[], &mut |file| {
        assert!(file.metadata()?.is_file());
        assert!(other.try_lock().is_err());
        assert!(fs::read(&eject)?.is_empty());
        // Reusing the pathname after the lock must never redirect ejection.
        fs::rename(&eject, &original)?;
        File::create_new(&eject)?;
        // SAFETY: both commands read descriptor flags and take no argument.
        let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
        let descriptor = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags & libc::O_ACCMODE, libc::O_RDWR);
        assert_ne!(flags & libc::O_DIRECT, 0);
        assert_ne!(descriptor & libc::FD_CLOEXEC, 0);
        #[repr(align(4096))]
        struct Block([u8; 4096]);
        let mut block = Block([0x42; 4096]);
        file.write_all(&block.0)?;
        file.sync_all()?;
        block.0.fill(0);
        file.rewind()?;
        file.read_exact(&mut block.0)?;
        assert_eq!(block.0, [0x42; 4096]);
        written = true;
        Ok(())
    })
    .unwrap();
    assert!(written);
    other.try_lock().unwrap();
    assert_eq!(fs::read(original).unwrap(), b"1\n");
    assert!(fs::read(eject).unwrap().is_empty());
    HOST.with_borrow(|h| {
        assert_eq!(h.unmounts, 1);
        assert_eq!(
            h.controls,
            [BLKGETSIZE64, BLKGETDISKSEQ, BLKSSZGET, BLKROGET].repeat(2)
        );
    });
}

#[test]
fn busy_or_reappearing_mount_aborts_before_acquiring_a_handle() {
    let device = selected();
    HOST.with_borrow_mut(|h| h.unmount_failed = true);
    let mut refused = |_: &mut File| panic!("busy device reached writer");
    let error = (crate::SYSTEM.acquire)(&device, &[], &mut refused).unwrap_err();
    assert!(error.to_string().contains("busy"));
    HOST.with_borrow_mut(|h| {
        h.unmount_failed = false;
        h.rescan_stale = true;
    });
    assert!((crate::SYSTEM.acquire)(&device, &[], &mut refused).is_err());
    HOST.with_borrow(|h| {
        assert_eq!(h.unmounts, 2);
        assert!(h.controls.is_empty());
    });
}

#[test]
fn exclusive_open_does_not_follow_links_or_ignore_a_competing_lock() {
    let target = find(&selected(), &[]).unwrap();
    let raw = (FIXTURE.paths)().dev.join("sdb");
    let eject = HOST.with_borrow(Host::eject_path);
    let competitor = File::open(&raw).unwrap();
    competitor.try_lock().unwrap();
    assert!(
        lock(&target)
            .unwrap_err()
            .to_string()
            .contains("another process")
    );
    drop(competitor);
    let redirect = tempfile::NamedTempFile::new().unwrap();
    fs::remove_file(&eject).unwrap();
    symlink(redirect.path(), &eject).unwrap();
    assert!(lock(&target).unwrap_err().to_string().contains("eject"));
    fs::remove_file(&raw).unwrap();
    symlink(redirect.path(), &raw).unwrap();
    assert!(
        lock(&target)
            .unwrap_err()
            .to_string()
            .contains("exclusively")
    );
    assert_eq!(redirect.as_file().metadata().unwrap().len(), 0);
}

#[test]
fn every_query_is_required_and_hotplug_prevents_ejection() {
    let target = find(&selected(), &[]).unwrap();
    let (raw, eject) = lock(&target).unwrap();
    for request in [BLKGETSIZE64, BLKGETDISKSEQ, BLKSSZGET, BLKROGET] {
        HOST.with_borrow_mut(|h| h.failed_ioctl = Some(request));
        assert!(inspect_handle(&raw).is_err());
    }
    drop((raw, eject));
    HOST.with_borrow_mut(|h| h.failed_ioctl = None);
    let device = selected();
    assert!(
        (crate::SYSTEM.acquire)(&device, &[], &mut |_| {
            HOST.with_borrow_mut(|h| h.sequence += 1);
            Ok(())
        })
        .is_err()
    );
    assert!(
        fs::read(HOST.with_borrow(Host::eject_path))
            .unwrap()
            .is_empty()
    );
}
