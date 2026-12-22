use super::*;
use serde_json::{Value, json};
use tempfile::TempDir;

const JSON: &[u8] = include_bytes!("../../tests/fixtures/linux-usb.json");
pub(super) const MOUNTS: &str = r"31 27 254:1 / / rw - ext4 /dev/vda1 rw
77 31 8:17 / /run/media/sam/My\040USB rw - vfat /dev/sdb1 rw";
pub(super) const SWAPS: &str = "Filename Type Size Used Priority\n";

// Build the relevant subset of sysfs under an ordinary directory. No
// administrative privileges, device nodes, symlinks or mounts are needed.
pub(super) struct Fixture {
    _root: TempDir,
    pub(super) devices: PathBuf,
    pub(super) class: PathBuf,
    pub(super) disk: PathBuf,
    pub(super) json: Value,
    usage: Usage,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let devices = root.path().canonicalize().unwrap().join("devices");
        let class = devices.join("pci0/usb1/1-2/host3/3-0-0-0/block");
        let disk = class.join("sdb");
        for dir in ["holders", "slaves", "queue", "sdb1/holders"] {
            fs::create_dir_all(disk.join(dir)).unwrap();
        }
        let usb = devices.join("pci0/usb1/1-2");
        for (attr, value) in [
            ("removable", "removable"),
            ("idVendor", "cafe"),
            ("idProduct", "beef"),
            ("serial", "THUMB008c42"),
        ] {
            fs::write(usb.join(attr), format!("{value}\n")).unwrap();
        }
        for (attr, value) in [
            ("dev", "8:16"),
            ("ro", "0"),
            ("size", "65536"),
            ("queue/logical_block_size", "512"),
            ("removable", "1"),
            ("diskseq", "76"),
            ("sdb1/dev", "8:17"),
            ("sdb1/ro", "0"),
            ("sdb1/size", "61440"),
            ("sdb1/partition", "1"),
            ("sdb1/start", "2048"),
        ] {
            fs::write(disk.join(attr), format!("{value}\n")).unwrap();
        }
        Self {
            _root: root,
            devices,
            class,
            disk,
            json: serde_json::from_slice(JSON).unwrap(),
            usage: usage(MOUNTS, SWAPS, BTreeSet::new(), |_| unreachable!()).unwrap(),
        }
    }

    fn candidates(&self) -> Vec<Candidate> {
        eligible(
            &serde_json::to_vec(&self.json).unwrap(),
            &self.usage,
            &self.class,
            &self.devices,
        )
        .unwrap_or_default()
    }

    fn one(&self) -> Candidate {
        let mut list = self.candidates();
        assert_eq!(list.len(), 1);
        list.pop().unwrap()
    }
}

#[test]
fn reject_internal_readers_and_conflicting_usb_serials() {
    let f = Fixture::new();
    let usb = f.devices.join("pci0/usb1/1-2");
    let first = f.one().device().unwrap();
    fs::write(usb.join("idProduct"), "cafe").unwrap();
    assert_ne!(first, f.one().device().unwrap());
    for (attr, value) in [
        ("removable", "fixed"),
        ("removable", "unknown"),
        ("serial", "THUMB1234"),
        ("idVendor", "0000"),
        ("idProduct", "invalid"),
    ] {
        let file = usb.join(attr);
        let before = fs::read(&file).unwrap();
        fs::write(&file, value).unwrap();
        assert!(f.candidates().is_empty());
        fs::remove_file(&file).unwrap();
        assert!(f.candidates().is_empty());
        fs::write(&file, before).unwrap();
    }
}

#[test]
fn registered_usb_requires_same_connection_and_partitions() {
    let mut f = Fixture::new();
    let mut initial = f.one();
    let device = initial.device().unwrap();
    assert_eq!(device.serial, "THUMB008c42");
    assert_eq!(device.model, "Flash drive");
    assert_eq!(device.volumes, ["My USB"]);
    assert_eq!(device.confirmation(), "ERASE 8C42");
    assert_eq!(device.id.len(), 64);
    assert_eq!(device, f.one().device().unwrap());
    assert_eq!(
        initial.release_one(),
        Some(("8:17".into(), "/run/media/sam/My USB".into()))
    );
    assert!(initial.release_one().is_none());
    f.usage.mounts.remove("8:17");
    f.json["blockdevices"][0]["children"][0]["mountpoints"] = json!([]);
    assert_eq!(initial, f.one());
    assert_ne!(device, initial.device().unwrap());
    fs::write(f.disk.join("diskseq"), "77").unwrap();
    assert_ne!(initial.device().unwrap(), f.one().device().unwrap());
    let seq77 = f.one().device().unwrap();
    f.json["blockdevices"][0]["children"][0]["partuuid"] = json!("replacement");
    assert_ne!(seq77, f.one().device().unwrap());
}

#[test]
fn only_usb_whole_disks_with_complete_metadata_qualify() {
    let mut f = Fixture::new();
    let good = f.json.clone();
    for (field, invalid) in [
        ("type", json!("loop")),
        ("tran", json!("sata")),
        ("tran", Value::Null),
        ("rm", json!(false)),
        ("ro", json!(true)),
        ("model", Value::Null),
        ("serial", Value::Null),
        ("serial", json!("0000")),
        ("serial", json!("12")),
        ("pkname", json!("dm-0")),
        ("log-sec", json!(4096)),
        ("size", json!(0)),
        ("size", json!(511)),
        ("maj:min", json!("0:2")),
        ("maj:min", json!("8:nan")),
        ("fstype", json!("LVM2_member")),
        ("mountpoints", json!(["/"])),
    ] {
        f.json = good.clone();
        f.json["blockdevices"][0][field] = invalid;
        assert!(f.candidates().is_empty(), "{field}");
    }
    for name in [
        "sdb0",
        "sd",
        "../sdb",
        "sd/../../../dev/null",
        "nvme0n1",
        "sdaaaa",
    ] {
        f.json = good.clone();
        f.json["blockdevices"][0]["name"] = json!(name);
        f.json["blockdevices"][0]["kname"] = json!(name);
        assert!(f.candidates().is_empty());
    }
    f.json = good.clone();
    f.json["blockdevices"][0]
        .as_object_mut()
        .unwrap()
        .remove("mountpoints");
    assert!(
        eligible(
            &serde_json::to_vec(&f.json).unwrap(),
            &f.usage,
            &f.class,
            &f.devices
        )
        .is_err()
    );
    let mut twin = good["blockdevices"][0].clone();
    twin["serial"] = json!("thumb008C42");
    f.json = json!({"blockdevices": [good["blockdevices"][0], twin]});
    assert!(f.candidates().is_empty());
}

#[test]
fn rejects_stacks_multi_disk_formats_and_partition_conflicts() {
    let mut f = Fixture::new();
    let good = f.json.clone();
    for (field, invalid) in [
        ("type", json!("md")),
        ("children", json!([good["blockdevices"][0]])),
        ("pkname", json!("sda")),
        ("ro", json!(true)),
        ("tran", json!("virtio")),
        ("size", json!(33554432)),
        ("start", json!(0)),
        ("start", Value::Null),
        ("start", json!(u64::MAX)),
        ("maj:min", json!("8:16")),
        ("name", json!("sdc1")),
        ("fstype", Value::Null),
        ("fstype", json!("swap")),
        ("fstype", json!("linux_raid_member")),
        ("fstype", json!("btrfs")),
        ("fstype", json!("LVM2_member")),
        ("fstype", json!("zfs_member")),
        ("fstype", json!("crypto_LUKS")),
        ("label", json!("\u{1b}[3munsafe")),
        ("mountpoints", json!(["/media/A", "/media/B"])),
    ] {
        f.json = good.clone();
        f.json["blockdevices"][0]["children"][0][field] = invalid;
        assert!(f.candidates().is_empty(), "{field}");
    }
    f.json = good;
    let mut overlap = f.json["blockdevices"][0]["children"][0].clone();
    overlap["name"] = json!("sdb2");
    overlap["kname"] = json!("sdb2");
    overlap["maj:min"] = json!("8:18");
    overlap["mountpoints"] = json!([]);
    f.json["blockdevices"][0]["children"]
        .as_array_mut()
        .unwrap()
        .push(overlap);
    assert!(f.candidates().is_empty());
}

#[test]
fn source_swap_system_hidden_and_ambiguous_mounts_are_protected() {
    let mut f = Fixture::new();
    for dev in ["8:16", "8:17"] {
        f.usage.protected.insert(dev.into());
        assert!(f.candidates().is_empty());
        f.usage.protected.clear();
    }
    for path in [
        "/",
        "/boot/efi",
        "/efi",
        "/home",
        "/cdrom",
        "/media",
        "/run/live/medium",
        "/run/media/a/b/c",
        "/media/../etc",
        "media/unsafe",
        "/media/bad\nname",
    ] {
        f.json["blockdevices"][0]["children"][0]["mountpoints"] = json!([path]);
        f.usage.mounts.insert("8:17".into(), vec![path.into()]);
        assert!(f.candidates().is_empty(), "{path}");
    }
    assert!(safe_mount(Path::new("/media/data")));
    f.json["blockdevices"][0]["children"][0]["mountpoints"] = json!([]);
    assert!(f.candidates().is_empty());
    f.usage = usage(
        MOUNTS,
        &format!("{SWAPS}/media/test\\040file file 10 1 5\n"),
        BTreeSet::new(),
        |p| {
            assert_eq!(p, Path::new("/media/test file"));
            Ok("8:17".into())
        },
    )
    .unwrap();
    assert!(f.usage.protected.contains("8:17"));
    for (mount, swap) in [
        ("bad", SWAPS),
        ("1 2 3 / /", SWAPS),
        ("1 2 0:0 /", SWAPS),
        (MOUNTS, "unidentified"),
        (MOUNTS, "Filename\nrelative file"),
        (MOUNTS, "Filename\n/missing file"),
    ] {
        assert!(usage(mount, swap, BTreeSet::new(), |_| anyhow::bail!("missing")).is_err());
    }
    assert_eq!(unescape(r"\011\012\134040"), "\t\n\\040");
}

#[test]
fn sysfs_is_independent_evidence_and_unreadable_data_fails_closed() {
    let f = Fixture::new();
    for (attr, bad) in [
        ("dev", "8:0"),
        ("ro", "1"),
        ("size", "1"),
        ("queue/logical_block_size", "4096"),
        ("removable", "0"),
        ("diskseq", "0"),
        ("sdb1/dev", "8:18"),
        ("sdb1/ro", "1"),
        ("sdb1/size", "1"),
        ("sdb1/partition", "2"),
        ("sdb1/start", "10"),
    ] {
        let path = f.disk.join(attr);
        let old = fs::read(&path).unwrap();
        fs::write(&path, bad).unwrap();
        assert!(f.candidates().is_empty(), "{attr}");
        fs::remove_file(&path).unwrap();
        assert!(f.candidates().is_empty(), "{attr}");
        fs::write(&path, old).unwrap();
    }
    for path in ["holders/dm-0", "sdb1/holders/md1", "slaves/loop0"] {
        let file = f.disk.join(path);
        fs::write(&file, "").unwrap();
        assert!(f.candidates().is_empty());
        fs::remove_file(&file).unwrap();
    }
    assert_eq!(f.candidates().len(), 1);
    fs::rename(f.disk.join("sdb1"), f.disk.join("sdb2")).unwrap();
    assert!(f.candidates().is_empty());
    fs::rename(f.disk.join("sdb2"), f.disk.join("sdb1")).unwrap();
    let usage = Usage {
        boot: super::boot::Boot::load(&f.devices, "root=/dev/sdb").unwrap(),
        ..Usage::default()
    };
    assert!(
        eligible(JSON, &usage, &f.class, &f.devices)
            .unwrap()
            .is_empty()
    );
    assert!(
        eligible(JSON, &f.usage, &f.class, &f.devices.join("virtual"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn direct_filesystems_and_unpartitioned_media_are_supported() {
    let mut f = Fixture::new();
    f.json["blockdevices"][0]
        .as_object_mut()
        .unwrap()
        .remove("children");
    assert!(f.candidates().is_empty()); // sysfs still reports sdb1
    fs::remove_dir_all(f.disk.join("sdb1")).unwrap();
    assert!(f.one().device().unwrap().volumes.is_empty());
    f.json["blockdevices"][0]["fstype"] = json!("exfat");
    assert_eq!(f.one().device().unwrap().volumes, ["sdb"]);
    f.json["blockdevices"][0]["mountpoints"] = json!(["/media/data"]);
    f.usage
        .mounts
        .insert("8:16".into(), vec!["/media/data".into()]);
    assert_eq!(
        f.one().release_one(),
        Some(("8:16".into(), "/media/data".into()))
    );
}

fn geometry() -> Geometry {
    Geometry {
        number: "8:16".into(),
        bytes: 33554432,
        sequence: 76,
        sector: 512,
        readonly: false,
    }
}

#[test]
fn kernel_measurements_must_match_the_selected_medium() {
    let candidate = Fixture::new().one();
    geometry().check(&candidate).unwrap();
    for invalid in [
        Geometry {
            number: "8:32".into(),
            ..geometry()
        },
        Geometry {
            bytes: 33553920,
            ..geometry()
        },
        Geometry {
            sequence: 77,
            ..geometry()
        },
        Geometry {
            sector: 4096,
            ..geometry()
        },
        Geometry {
            readonly: true,
            ..geometry()
        },
    ] {
        assert!(invalid.check(&candidate).is_err());
    }
}

#[test]
fn only_successful_locked_writes_eject_the_original_device() {
    let f = Fixture::new();
    let mounted = f.one();
    let device = mounted.device().unwrap();
    let mut unmounted = mounted.clone();
    unmounted.release_one().unwrap();
    let marker = f.disk.join("eject-marker");
    for fault in [
        "none",
        "selection",
        "busy",
        "remount",
        "lock",
        "swap",
        "geometry",
        "write",
        "eject",
        "late",
    ] {
        let mut lookup = 0;
        let mut probes = 0;
        let mut wrote = false;
        fs::write(&marker, "").unwrap();
        let result = transfer(
            &device,
            |expected| {
                lookup += 1;
                let mut actual = if lookup == 1 {
                    mounted.clone()
                } else {
                    unmounted.clone()
                };
                assert_eq!(&actual.device()?, expected);
                if matches!(
                    (fault, lookup),
                    ("selection", 1) | ("remount", 2) | ("swap", 3)
                ) {
                    actual.sequence += 1;
                }
                Ok(actual)
            },
            |path, number| {
                assert_eq!(path, Path::new("/run/media/sam/My USB"));
                assert_eq!(number, "8:17");
                ensure!(fault != "busy", "busy");
                Ok(())
            },
            |target| {
                assert_eq!(target, &unmounted);
                ensure!(fault != "lock", "exclusive lock refused");
                let eject = File::options()
                    .read(true)
                    .write(fault != "eject")
                    .open(&marker)?;
                Ok((tempfile::tempfile()?, eject))
            },
            |raw| {
                probes += 1;
                assert_eq!(raw.metadata()?.len(), if probes == 1 { 0 } else { 6 });
                let mut handle = geometry();
                if fault == "geometry" || (fault == "late" && probes == 2) {
                    handle.sequence += 1;
                }
                Ok(handle)
            },
            |raw| {
                assert!(fs::read(&marker)?.is_empty());
                wrote = true;
                raw.write_all(b"sample")?;
                ensure!(fault != "write", "verification failed");
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), fault == "none", "{fault}");
        assert_eq!(
            wrote,
            matches!(fault, "none" | "late" | "write" | "eject"),
            "{fault}"
        );
        assert_eq!(
            fs::read(&marker).unwrap() == b"1\n",
            fault == "none",
            "{fault}"
        );
    }
}
