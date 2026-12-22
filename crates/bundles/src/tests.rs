//! File-backed sysfs, authenticated release fixtures and simulated mount
//! operations. No test creates a device, calls mount or contacts GitHub.
use super::*;
use crate::mounts::{MountOps, available_bytes};
use anyhow::bail;
use runfob_release::fixtures;
use std::{
    cell::RefCell,
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};
use tempfile::{TempDir, tempdir};

const TOOLS_CHOSEN: [&str; 2] = ["rust", "node"];
fn chosen() -> Vec<String> {
    TOOLS_CHOSEN.map(String::from).to_vec()
}

fn payload(id: &str) -> Vec<u8> {
    vec![id.as_bytes().iter().fold(0u8, |a, b| a.wrapping_add(*b)); 131072]
}

struct Fixture {
    _root: TempDir,
    sys: PathBuf,
    dev: PathBuf,
    state: PathBuf,
}

fn fixture_root(dir: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(dir)?.is_dir(),
        "unexpected state symlink"
    );
    Ok(())
}

fn regular_fixture(file: &File, seq: u64, dev: &str) -> Result<()> {
    ensure!(
        file.metadata()?.is_file() && seq == 72 && dev.starts_with("8:"),
        "wrong fixture device"
    );
    Ok(())
}

impl Fixture {
    fn new(mode: &str, delivery: Delivery) -> Result<Self> {
        let root = tempdir()?;
        let state = root.path().join("runfob");
        let sys = root.path().join("usb1/block");
        let dev = root.path().join("dev");
        let disk = sys.join("sdb");
        fs::create_dir(&state)?;
        fs::create_dir_all(disk.join("queue"))?;
        fs::create_dir(&dev)?;
        let release = fixtures::release_with(payload);
        fs::write(state.join("disk"), "/dev/sdb\n")?;
        fs::write(state.join("diskseq"), "72\n")?;
        fs::write(
            state.join("host.sha256"),
            &release.component("host")?.sha256,
        )?;
        fs::write(state.join("mode"), mode)?;
        fs::write(disk.join("diskseq"), "72\n")?;
        let capacity = runfob_media::minimum_bytes(&release, &chosen(), delivery)?;
        fs::write(disk.join("size"), (capacity / 512).to_string())?;
        fs::write(disk.join("queue/logical_block_size"), "512\n")?;

        for (i, extent) in runfob_media::extents(&release, &chosen(), delivery)?
            .iter()
            .enumerate()
        {
            let number = i + 1;
            let name = format!("sdb{number}");
            let part = disk.join(&name);
            fs::create_dir(&part)?;
            fs::write(part.join("partition"), number.to_string())?;
            fs::write(part.join("start"), (extent.offset / 512).to_string())?;
            fs::write(part.join("size"), (extent.length / 512).to_string())?;
            fs::write(part.join("dev"), format!("8:{}", 16 + number))?;
            fs::write(
                part.join("uevent"),
                format!("DEVNAME={name}\nPARTNAME={}\n", extent.name),
            )?;
            let mut file = File::create(dev.join(&name))?;
            match number {
                3 => {
                    file.write_all(&(release.json.len() as u32).to_le_bytes())?;
                    file.write_all(&release.json)?;
                    file.write_all(&release.signature)?;
                }
                4 => file.write_all(b"encrypted fixture")?,
                5.. => file.write_all(&payload(&extent.name[7..].to_ascii_lowercase()))?,
                _ => {}
            }
            file.set_len(extent.length)?;
        }
        // A decoy drive with matching names must never be selected.
        fs::create_dir_all(sys.join("sda/sda4"))?;
        fs::write(sys.join("sda/sda4/uevent"), "PARTNAME=RUNFOB_VAULT\n")?;
        Ok(Self {
            _root: root,
            state,
            dev,
            sys,
        })
    }

    fn drive(&self) -> Result<Drive> {
        Drive::find(
            &self.state,
            &self.sys,
            &self.dev,
            fixture_root,
            regular_fixture,
        )
    }

    fn boot(&self) -> Result<BootDisk> {
        BootDisk::discover(self.drive()?, |mut file| {
            let mut length = [0; 4];
            file.read_exact(&mut length)?;
            let n = u32::from_le_bytes(length);
            ensure!(n <= 65536, "bad fixture length");
            let mut json = vec![0; n as usize];
            let mut signature = [0; 64];
            file.read_exact(&mut json)?;
            file.read_exact(&mut signature)?;
            Release::verify_with_key(&json, &signature, &fixtures::public_key())
        })
    }

    fn media_lost(&self) -> Result<()> {
        fs::write(self.sys.join("sdb/diskseq"), "73\n")?;
        Ok(())
    }

    fn clean(&self) -> bool {
        !self.state.join("bundles").exists() && !self.state.join(".bundle-cache").exists()
    }
}

#[derive(Default)]
struct Fake {
    events: RefCell<Vec<String>>,
    fail: &'static str,
}

impl Fake {
    fn fault(fail: &'static str) -> Self {
        Self {
            fail,
            ..Self::default()
        }
    }

    fn record(&self, event: String) {
        self.events.borrow_mut().push(event);
    }
}

impl MountOps for Fake {
    fn available(&self) -> Result<u64> {
        if self.fail == "meminfo" {
            bail!("no memory reading")
        }
        Ok(if self.fail == "memory" {
            5 << 30
        } else {
            8 << 30
        })
    }

    fn tmpfs(&self, _: &Path, bytes: u64) -> Result<()> {
        assert_eq!(bytes, 1024 * 1024 + 3 * 131072);
        self.record("tmpfs".into());
        ensure!(self.fail != "tmpfs", "tmpfs mount failed");
        Ok(())
    }

    fn squashfs(&self, dir: &Path, source: &File, bytes: u64) -> Result<()> {
        let id = dir.file_name().unwrap().to_str().unwrap();
        let kind = if source.metadata()?.len() == bytes {
            "ram"
        } else {
            "usb"
        };
        let mut data = Vec::new();
        source.take(bytes).read_to_end(&mut data)?;
        assert_eq!(data, payload(id));
        self.record(format!("mount {id} {kind}"));
        ensure!(self.fail != id, "simulated loop failure");
        Ok(())
    }

    fn unmount(&self, dir: &Path) -> Result<()> {
        self.record(format!(
            "detach {}",
            dir.file_name().unwrap().to_str().unwrap()
        ));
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
        self.record(format!("fetch {id}"));
        assert_eq!(token.map(Secret::expose), Some("release-only"));
        if self.fail == "network" {
            bail!(MountError::Network);
        }
        let item = release.component(id)?;
        let path = dir.join(&item.filename);
        let mut data = payload(id);
        if self.fail == "digest" {
            data[3] ^= 0x40;
        }
        fs::write(&path, data)?;
        progress(0);
        progress(item.bytes);
        Ok(path)
    }
}

fn prepare(disk: &BootDisk, ops: &Fake, delivery: Delivery) -> Result<()> {
    disk.prepare(
        ops,
        &chosen(),
        delivery,
        Some(&Secret::new("release-only")),
        |_| {},
    )
}

fn category(result: Result<()>) -> MountError {
    *result.unwrap_err().downcast_ref::<MountError>().unwrap()
}

#[test]
fn signed_metadata_binds_the_booted_host() -> Result<()> {
    let f = Fixture::new("usb", Delivery::Preload)?;
    assert!(BootDisk::discover(f.drive()?, runfob_media::read_meta).is_err());
    let disk = f.boot()?;
    assert_eq!(disk.mode, BootMode::Usb);
    assert!(disk.clone().present());
    fs::write(f.state.join("host.sha256"), "incorrect")?;
    assert!(f.boot().is_err());
    let mut meta = File::options().write(true).open(f.dev.join("sdb3"))?;
    meta.seek(std::io::SeekFrom::Start(30))?;
    meta.write_all(&[0])?;
    assert!(
        f.boot()
            .unwrap_err()
            .to_string()
            .contains("invalid signed release")
    );
    Ok(())
}

#[test]
fn errors_before_decryption_on_invalid_identity_or_layout() -> Result<()> {
    let f = Fixture::new("usb", Delivery::Preload)?;
    for (field, invalid) in [
        ("runfob/mode", "toram"),
        ("runfob/disk", "/dev/sdb/../../other"),
        ("runfob/disk", "/dev/sdb1"),
        ("runfob/disk", "sdb"),
        ("runfob/diskseq", "0"),
        ("usb1/block/sdb/diskseq", "different"),
        ("usb1/block/sdb/size", "not-a-sector-count"),
        ("usb1/block/sdb/size", "1024"),
        ("usb1/block/sdb/size", "18446744073709551615"),
        ("usb1/block/sdb/queue/logical_block_size", "4096"),
        ("usb1/block/sdb/sdb1/uevent", "PARTNAME=RUNFOB_VAULT"),
        (
            "usb1/block/sdb/sdb3/uevent",
            "PARTNAME=RUNFOB_META\nPARTNAME=RUNFOB_META",
        ),
        ("usb1/block/sdb/sdb3/size", "1"),
        ("usb1/block/sdb/sdb4/partition", "3"),
        ("usb1/block/sdb/sdb4/start", "0"),
        ("usb1/block/sdb/sdb4/size", "32760"),
        ("usb1/block/sdb/sdb5/uevent", "PARTNAME=RUNFOB_RUST"),
        ("usb1/block/sdb/sdb6/uevent", "PARTNAME=RUNFOB_UNKNOWN"),
        ("usb1/block/sdb/sdb7/uevent", "PARTNAME=RUNFOB_NODE"),
        ("usb1/block/sdb/sdb7/uevent", "unknown"),
    ] {
        let path = f._root.path().join(field);
        let old = fs::read(&path)?;
        fs::write(&path, invalid)?;
        assert!(f.boot().is_err(), "{field}={invalid}");
        fs::write(path, old)?;
    }
    fs::create_dir(f.sys.join("sdb/sdb10"))?;
    assert!(f.boot().is_err());
    fs::remove_dir(f.sys.join("sdb/sdb10"))?;
    fs::rename(f.sys.join("sdb/sdb5"), f.sys.join("other"))?;
    assert!(f.boot().is_err());
    Ok(())
}

#[test]
fn rejects_an_internal_or_foreign_partition() -> Result<()> {
    let f = Fixture::new("usb", Delivery::Preload)?;
    let internal = f._root.path().join("internal");
    fs::rename(&f.sys, &internal)?;
    assert!(Drive::find(&f.state, &internal, &f.dev, fixture_root, regular_fixture).is_err());
    #[cfg(unix)]
    {
        fs::rename(&internal, &f.sys)?;
        fs::rename(f.sys.join("sdb/sdb3"), f.sys.join("sda/sdb3"))?;
        std::os::unix::fs::symlink(f.sys.join("sda/sdb3"), f.sys.join("sdb/sdb3"))?;
        assert!(f.boot().is_err());
    }
    Ok(())
}

#[test]
fn vault_access_is_pinned_and_only_the_vault_can_be_written() -> Result<()> {
    let f = Fixture::new("safe", Delivery::Download)?;
    let disk = f.boot()?;
    assert_eq!(disk.mode, BootMode::Safe);
    let mut source = disk.vault(false)?;
    assert!(source.write_all(b"wrong").is_err());
    let mut buf = [0; 17];
    source.read_exact(&mut buf)?;
    assert_eq!(&buf, b"encrypted fixture");
    drop(source);
    disk.vault(true)?.write_all(b"updated")?;
    assert!(disk.drive.partition("RUNFOB_OS", true).is_err());
    assert!(disk.drive.partition("other", false).is_err());
    fs::write(f.sys.join("sdb/sdb4/dev"), "8:2")?;
    assert!(disk.vault(true).is_err());
    fs::write(f.sys.join("sdb/sdb4/dev"), "8:20")?;
    assert!(disk.vault(false).is_ok());
    fs::write(f.dev.join("sdb4"), "wrong size")?;
    assert!(disk.vault(true).is_err());
    f.media_lost()?;
    assert!(!disk.present());
    assert!(disk.vault(true).is_err());
    assert_eq!(
        category(prepare(&disk, &Fake::default(), Delivery::Download)),
        MountError::Media
    );
    Ok(())
}

#[test]
fn preload_order_and_memory_backing_follow_boot_mode() -> Result<()> {
    for mode in ["usb", "safe", "ram"] {
        let f = Fixture::new(mode, Delivery::Preload)?;
        let disk = f.boot()?;
        let ops = Fake::default();
        let mut progress = Vec::new();
        disk.prepare(&ops, &chosen(), Delivery::Preload, None, |message| {
            progress.push(message.to_owned())
        })?;
        assert!(progress.last().unwrap().ends_with("100%"));
        let events = ops.events.borrow();
        if mode == "ram" {
            assert_eq!(
                events.as_slice(),
                [
                    "tmpfs",
                    "mount worker ram",
                    "mount node ram",
                    "mount rust ram"
                ]
            );
        } else {
            assert_eq!(
                events.as_slice(),
                ["mount worker usb", "mount node usb", "mount rust usb"]
            );
        }
        for id in ["worker", "node", "rust"] {
            assert!(f.state.join("bundles").join(id).is_dir());
        }
        for id in ["native", "python"] {
            assert!(!f.state.join("bundles").join(id).exists());
        }
        // A second transaction cannot replace successful mounts.
        assert_eq!(
            category(prepare(&disk, &Fake::default(), Delivery::Preload)),
            MountError::System
        );
        assert!(f.state.join("bundles/worker").is_dir());
    }
    Ok(())
}

#[test]
fn every_download_is_verified_then_mounted_from_private_ram() -> Result<()> {
    for mode in ["usb", "safe", "ram"] {
        let f = Fixture::new(mode, Delivery::Download)?;
        let ops = Fake::default();
        prepare(&f.boot()?, &ops, Delivery::Download)?;
        assert_eq!(
            ops.events.borrow().as_slice(),
            [
                "tmpfs",
                "fetch worker",
                "fetch node",
                "fetch rust",
                "mount worker ram",
                "mount node ram",
                "mount rust ram",
            ]
        );
        assert_eq!(fs::read_dir(f.state.join(".bundle-cache"))?.count(), 0);
    }
    Ok(())
}

#[test]
fn failure_rolls_back_in_reverse_and_allows_clean_retry() -> Result<()> {
    let f = Fixture::new("ram", Delivery::Download)?;
    let disk = f.boot()?;
    for (fault, error) in [
        ("meminfo", MountError::System),
        ("memory", MountError::Memory),
        ("tmpfs", MountError::System),
        ("network", MountError::Network),
        ("digest", MountError::Invalid),
        ("worker", MountError::System),
        ("rust", MountError::System),
    ] {
        let ops = Fake::fault(fault);
        assert_eq!(category(prepare(&disk, &ops, Delivery::Download)), error);
        assert!(f.clean(), "{fault}");
        if fault == "rust" {
            assert!(ops.events.borrow().ends_with(&[
                "detach node".into(),
                "detach worker".into(),
                "detach .bundle-cache".into(),
            ]));
        }
    }
    prepare(&disk, &Fake::default(), Delivery::Download)?;
    Ok(())
}

#[test]
fn no_mount_before_every_hash_and_layout_check_passes() -> Result<()> {
    let f = Fixture::new("usb", Delivery::Preload)?;
    let disk = f.boot()?;
    let ops = Fake::default();
    for tools in [
        vec![],
        vec!["node".into(), "node".into()],
        vec!["../node".into()],
    ] {
        assert_eq!(
            category(disk.prepare(&ops, &tools, Delivery::Preload, None, |_| {})),
            MountError::Invalid
        );
    }
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Download)),
        MountError::Invalid
    );
    let mut file = File::options().write(true).open(f.dev.join("sdb7"))?;
    file.write_all(b"tamper")?;
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Preload)),
        MountError::Invalid
    );
    assert!(ops.events.borrow().is_empty());
    assert!(f.clean());
    Ok(())
}

#[test]
fn usb_device_replacement_between_verification_and_mount_is_fatal() -> Result<()> {
    let f = Fixture::new("ram", Delivery::Preload)?;
    let disk = f.boot()?;
    let ops = Fake::default();
    let result = disk.prepare(&ops, &chosen(), Delivery::Preload, None, |message| {
        if message.ends_with("rust · 100%") {
            f.media_lost().unwrap();
        }
    });
    assert_eq!(category(result), MountError::Media);
    assert!(f.clean());
    Ok(())
}

#[test]
fn memory_units_are_explicit_and_bounded() -> Result<()> {
    assert_eq!(
        available_bytes("MemTotal: 1048576 kB\nMemAvailable:  1024 kB\n")?,
        1048576
    );
    for input in [
        "",
        "MemAvailable:",
        "MemAvailable: 1",
        "MemAvailable: 1 MiB",
        "MemAvailable: 18446744073709551615 kB",
        "MemAvailable: 1 kB extra",
    ] {
        assert!(available_bytes(input).is_err());
    }
    Ok(())
}

#[test]
fn unaligned_squashfs_is_rejected_without_allocating_or_mounting() -> Result<()> {
    let f = Fixture::new("ram", Delivery::Preload)?;
    let mut disk = f.boot()?;
    disk.release = fixtures::release(b"not sector aligned");
    let ops = Fake::default();
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Preload)),
        MountError::Invalid
    );
    assert!(ops.events.borrow().is_empty());
    assert!(f.clean());
    Ok(())
}

#[test]
fn verified_source_is_pinned_through_a_path_substitution() -> Result<()> {
    let f = Fixture::new("usb", Delivery::Preload)?;
    let disk = f.boot()?;
    let ops = Fake::default();
    let node = f.dev.join("sdb6");
    disk.prepare(&ops, &chosen(), Delivery::Preload, None, |message| {
        if message.ends_with("node · 100%") {
            fs::rename(&node, f.dev.join("old")).unwrap();
            fs::write(&node, b"tampered").unwrap();
        }
    })?;
    // The simulated mount validates the actual payload it receives.
    assert!(ops.events.borrow().iter().any(|e| e == "mount node usb"));
    assert_eq!(fs::read(node)?, b"tampered");
    Ok(())
}

#[test]
fn public_api_stops_before_touching_devices_when_the_boot_state_is_missing() -> Result<()> {
    if !Path::new("/run/runfob").try_exists()? {
        assert!(BootDisk::open().is_err());
    }
    let f = Fixture::new("usb", Delivery::Preload)?;
    let disk = f.boot()?;
    f.media_lost()?;
    assert_eq!(
        category(disk.mount(&chosen(), Delivery::Preload, None, |_| {})),
        MountError::Media
    );
    assert!(f.clean());
    Ok(())
}

#[cfg(not(target_os = "linux"))]
#[test]
fn non_linux_platform_cannot_perform_any_live_operation() -> Result<()> {
    let dir = tempdir()?;
    let file = tempfile::tempfile_in(dir.path())?;
    let release = fixtures::release_with(payload);
    let live = native::LIVE;
    assert!(native::check_root(dir.path()).is_err());
    assert!(native::check_handle(&file, 42, "8:2").is_err());
    assert!(live.available().is_err());
    assert!(live.tmpfs(dir.path(), 4096).is_err());
    assert!(live.squashfs(dir.path(), &file, 4096).is_err());
    assert!(live.unmount(dir.path()).is_err());
    assert!(
        live.download(&release, "node", dir.path(), None, &mut |_| {})
            .is_err()
    );
    Ok(())
}

#[test]
fn missing_state_and_removal_during_download_fail_closed() -> Result<()> {
    let f = Fixture::new("ram", Delivery::Download)?;
    let disk = f.boot()?;
    fs::remove_file(f.state.join("disk"))?;
    assert!(f.boot().unwrap_err().to_string().contains("reading"));
    let ops = Fake::default();
    let result = disk.prepare(
        &ops,
        &chosen(),
        Delivery::Download,
        Some(&Secret::new("release-only")),
        |message| {
            if message.ends_with("worker · 100%") {
                f.media_lost().unwrap();
            }
        },
    );
    assert_eq!(category(result), MountError::Media);
    assert_eq!(
        ops.events.borrow().as_slice(),
        ["tmpfs", "fetch worker", "detach .bundle-cache"]
    );
    assert!(f.clean());
    Ok(())
}

#[test]
fn no_cache_overwrite_and_interrupted_ram_copy_rolls_back() -> Result<()> {
    let f = Fixture::new("ram", Delivery::Preload)?;
    let disk = f.boot()?;
    let ops = Fake::default();
    let cache = f.state.join(".bundle-cache");
    fs::create_dir(&cache)?;
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Preload)),
        MountError::System
    );
    assert!(ops.events.borrow().is_empty());
    assert!(cache.is_dir());
    fs::remove_dir(cache)?;
    File::options()
        .write(true)
        .open(f.dev.join("sdb5"))?
        .write_all(b"incorrect")?;
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Preload)),
        MountError::Invalid
    );
    assert!(f.clean());
    fs::remove_file(f.dev.join("sdb5"))?;
    assert_eq!(
        category(prepare(&disk, &ops, Delivery::Preload)),
        MountError::Media
    );
    assert!(f.clean());
    Ok(())
}

#[test]
fn transfer_failures_distinguish_capacity_media_and_corruption() {
    use std::io::{Error, ErrorKind};
    for (kind, present, expected) in [
        (ErrorKind::StorageFull, true, MountError::Memory),
        (ErrorKind::OutOfMemory, true, MountError::Memory),
        (ErrorKind::UnexpectedEof, true, MountError::Invalid),
        (ErrorKind::UnexpectedEof, false, MountError::Media),
        (ErrorKind::PermissionDenied, true, MountError::System),
    ] {
        let error = anyhow::Error::new(Error::from(kind)).context("copying signed extent");
        assert_eq!(
            category(Err(mounts::transfer_error(error, present))),
            expected
        );
    }
}
