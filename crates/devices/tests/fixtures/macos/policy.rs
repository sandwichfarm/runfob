// Synthetic data only. The drive, hub, volumes and system snapshot do not
// reference the machine running the tests.
use super::*;
use serde_json::{Value as Json, json};
use std::cell::RefCell;
use std::rc::Rc;

struct Fixture {
    physical: Json,
    apfs: Json,
    registry: Json,
    info: Json,
    slice: Json,
    extra_slices: Vec<Json>,
    mounts: Json,
}

impl Default for Fixture {
    fn default() -> Self {
        let info: Json = plist::from_bytes(include_bytes!("info.plist")).unwrap();
        let mut slice = info.clone();
        slice.as_object_mut().unwrap().remove("VirtualOrPhysical");
        slice["DeviceIdentifier"] = json!("disk7s1");
        slice["DeviceNode"] = json!("/dev/disk7s1");
        slice["MediaName"] = json!("");
        slice["Content"] = json!("Microsoft Basic Data");
        slice["WholeDisk"] = json!(false);
        slice["PartitionMapPartition"] = json!(true);
        slice["PartitionMapPartitionOffset"] = json!(1048576);
        slice["MountPoint"] = json!("/Volumes/Build drive");
        for key in ["Size", "IOKitSize", "TotalSize"] {
            slice[key] = json!(34357641216u64);
        }
        Self {
            physical: plist::from_bytes(include_bytes!("physical.plist")).unwrap(),
            apfs: plist::from_bytes(include_bytes!("apfs.plist")).unwrap(),
            registry: plist::from_bytes(include_bytes!("ioreg.plist")).unwrap(),
            info,
            slice,
            extra_slices: vec![],
            mounts: json!({"AllDisksAndPartitions":[{"DeviceIdentifier":"disk8","APFSVolumes":[{"DeviceIdentifier":"disk8s1","VolumeUUID":"V-1","OSInternal":false}]}]}),
        }
    }
}

impl Fixture {
    fn read(&self, command: &str, args: &[&str]) -> Result<Vec<u8>> {
        let data = match (command, args) {
            (IOREG, _) if self.registry.is_null() => return Ok(Vec::new()),
            (IOREG, ["-a", "-r", "-c", "IOUSBHostDevice", "-w", "0"]) => &self.registry,
            (DISKUTIL, ["list", "-plist", "physical"]) => &self.physical,
            (DISKUTIL, ["apfs", "list", "-plist"]) => &self.apfs,
            (DISKUTIL, ["info", "-plist", "disk7"]) => &self.info,
            (DISKUTIL, ["info", "-plist", "disk7s1"]) => &self.slice,
            (DISKUTIL, ["info", "-plist", bsd]) => self
                .extra_slices
                .iter()
                .find(|slice| slice["DeviceIdentifier"] == *bsd)
                .expect("unexpected partition query"),
            (DISKUTIL, ["list", "-plist", "disk8"]) => &self.mounts,
            _ => panic!("unspecified system command {command} {args:?}"),
        };
        let mut bytes = vec![];
        plist::to_writer_xml(&mut bytes, data)?;
        Ok(bytes)
    }

    fn scan(&self) -> Result<Vec<Candidate>> {
        self.excluding("disk3s1s1")
    }

    fn excluding(&self, path_bsd: &str) -> Result<Vec<Candidate>> {
        let source = PathBuf::from("/Volumes/Build drive/release");
        inventory(
            std::slice::from_ref(&source),
            |p, a| self.read(p, a),
            |p| Ok(if p == source { path_bsd } else { "disk3s1s1" }.to_owned()),
        )
    }

    fn disk(&mut self) -> &mut Json {
        &mut self.physical["AllDisksAndPartitions"][1]
    }

    fn part(&mut self) -> &mut Json {
        &mut self.disk()["Partitions"][0]
    }

    fn unmount(&mut self) {
        self.part().as_object_mut().unwrap().remove("MountPoint");
        self.slice["MountPoint"] = json!("");
    }

    fn usb(&mut self) -> &mut Json {
        &mut self.registry[0]["IORegistryEntryChildren"][0]
    }

    fn media(&mut self) -> &mut Json {
        &mut self.usb()["IORegistryEntryChildren"][0]["IORegistryEntryChildren"][0]
    }

    fn user_apfs() -> Self {
        let mut f = Self::default();
        f.part()["Content"] = json!("Apple_APFS");
        f.slice["Content"] = json!("Apple_APFS");
        f.part().as_object_mut().unwrap().remove("VolumeName");
        f.unmount();
        f.apfs["Containers"].as_array_mut().unwrap().push(json!({
            "ContainerReference":"disk8", "APFSContainerUUID":"C-8",
            "Fusion":false, "PhysicalStores":[{"DeviceIdentifier":"disk7s1"}],
            "Volumes":[{"DeviceIdentifier":"disk8s1","APFSVolumeUUID":"V-1",
                "Name":"Workshop","Roles":[], "Locked":false}]
        }));
        f
    }

    fn runfob() -> Self {
        let mut f = Self::default();
        f.unmount();
        f.info["Bootable"] = json!(true);
        let mut partitions = vec![];
        for (index, (name, content)) in [
            ("RUNFOB_EFI", "EFI"),
            ("RUNFOB_OS", "Linux Filesystem"),
            ("RUNFOB_META", "0FC63DAF-8483-4772-8E79-3D69D8477DE4"),
            ("RUNFOB_VAULT", "Linux"),
            ("RUNFOB_WORKER", "Linux Filesystem Data"),
        ]
        .into_iter()
        .enumerate()
        {
            let bsd = format!("disk7s{}", index + 1);
            let mut info = f.slice.clone();
            info["DeviceIdentifier"] = json!(bsd);
            info["DeviceNode"] = json!(format!("/dev/{bsd}"));
            info["Content"] = json!(content);
            info["MediaName"] = json!(name);
            info["Bootable"] = json!(index == 0);
            info["PartitionMapPartitionOffset"] = json!((index + 1) << 20);
            for key in ["Size", "TotalSize", "IOKitSize"] {
                info[key] = json!(1048576);
            }
            partitions.push(json!({"DeviceIdentifier":bsd,"Content":content,"Size":1048576}));
            if index == 0 {
                f.slice = info;
            } else {
                f.extra_slices.push(info);
            }
        }
        f.disk()["Partitions"] = json!(partitions);
        f
    }
}

pub(super) fn ready() -> Candidate {
    Fixture::default().scan().unwrap().remove(0)
}

#[cfg(target_os = "macos")]
pub(super) fn fixture_read(command: &str, args: &[&str], mounted: bool) -> Result<Vec<u8>> {
    let mut f = Fixture::default();
    if !mounted {
        f.unmount();
    }
    f.read(command, args)
}

#[test]
fn identify_drive_preserving_selection_across_unmount() {
    let c = ready();
    assert_eq!(c.device.volumes, ["Build drive"]);
    assert_eq!(c.device.serial, "RF8DR9S417");
    assert_eq!(c.device.model, "Fixture Flash Media");
    assert_eq!(c.device.bytes, 32 << 30);
    assert_eq!(c.usb.rdev, (1 << 24) | 27);
    assert!(c.mounted);
    assert!(!c.device.id.contains("disk7"));
    let mut f = Fixture::default();
    f.unmount();
    let after = f.scan().unwrap().remove(0);
    assert!(!after.mounted);
    assert_eq!(after.device, c.device);
    f.part()["DiskUUID"] = json!("another-partition");
    assert_ne!(f.scan().unwrap()[0].device, c.device);
    f = Fixture::default();
    f.usb()["locationID"] = json!(987654);
    assert_ne!(f.scan().unwrap()[0].device, c.device);
    f = Fixture::default();
    f.media()["IORegistryEntryID"] = json!(800);
    assert_ne!(f.scan().unwrap()[0].device, c.device);
    f = Fixture::default();
    f.info["VirtualOrPhysical"] = json!("Unknown");
    assert_eq!(f.scan().unwrap()[0].device, c.device);
    f.disk().as_object_mut().unwrap().remove("Partitions");
    assert!(f.scan().unwrap()[0].device.volumes.is_empty());
}

#[test]
fn missing_unsafe_and_conflicting_disk_evidence_fails_closed() {
    let original = Fixture::default();
    for key in original.info.as_object().unwrap().keys() {
        let mut f = Fixture::default();
        f.info.as_object_mut().unwrap().remove(key);
        assert!(
            f.scan().unwrap_or_default().is_empty(),
            "omitting {key} must fail"
        );
    }
    for (key, bad) in [
        ("DeviceIdentifier", json!("disk9")),
        ("ParentWholeDisk", json!("disk2")),
        ("DeviceNode", json!("/dev/disk1")),
        ("MediaName", json!("Bad\u{1b}[1m")),
        ("BusProtocol", json!("SATA")),
        ("VirtualOrPhysical", json!("Virtual")),
        ("WholeDisk", json!(false)),
        ("Internal", json!(true)),
        ("SystemImage", json!(true)),
        ("Bootable", json!(true)),
        ("Ejectable", json!(false)),
        ("RemovableMedia", json!(false)),
        ("WritableMedia", json!(false)),
        ("OSInternalMedia", json!(true)),
        ("RAIDMaster", json!(true)),
        ("RAIDSlice", json!(true)),
        ("DeviceBlockSize", json!(4096)),
        ("Size", json!(1)),
        ("TotalSize", json!(2)),
        ("IOKitSize", json!(3)),
    ] {
        let mut f = Fixture::default();
        f.info[key] = bad;
        assert!(f.scan().unwrap().is_empty(), "{key}");
    }
    for (key, bad) in [
        ("DeviceIdentifier", json!("disk1s2")),
        ("DeviceIdentifier", json!("disk7")),
        ("Content", json!("Apple_RAID")),
        ("Content", json!("Apple_Boot")),
        ("Content", json!("Apple_CoreStorage")),
        ("Content", json!("Apple_APFS_Recovery")),
        ("Content", json!("Apple_APFS")),
        ("VolumeName", json!("\u{202e}unsafe")),
        ("OSInternal", json!(true)),
        (
            "Partitions",
            json!([{"DeviceIdentifier":"disk7s1s2","Size":1024}]),
        ),
    ] {
        let mut f = Fixture::default();
        if key == "Content" {
            f.slice["Content"] = bad.clone();
        }
        f.part()[key] = bad;
        assert!(f.scan().unwrap().is_empty(), "{key}");
    }
}

#[test]
fn inactive_runfob_can_be_rewritten_while_system_and_unknown_layouts_stay_blocked() {
    let mut f = Fixture::runfob();
    assert_eq!(f.scan().unwrap().len(), 1);
    assert!(f.excluding("disk7s2").unwrap().is_empty());
    f.extra_slices[0]["Bootable"] = json!(true);
    assert!(f.scan().unwrap().is_empty());
    f = Fixture::runfob();
    f.extra_slices[0]["MediaName"] = json!("Another Linux volume");
    assert!(f.scan().unwrap().is_empty());
    for kind in ["ZFS", "Microsoft LDM Data", "Linux RAID", "Unknown", ""] {
        let mut f = Fixture::default();
        f.part()["Content"] = json!(kind);
        f.slice["Content"] = json!(kind);
        assert!(f.scan().unwrap().is_empty(), "{kind}");
    }
    let mut f = Fixture::default();
    f.disk().as_object_mut().unwrap().remove("Partitions");
    f.disk()["Content"] = json!("");
    f.info["Content"] = json!("");
    assert_eq!(f.scan().unwrap().len(), 1);
}

#[test]
fn inspect_every_partition_even_if_the_whole_disk_is_not_bootable() {
    let first = ready();
    let mut f = Fixture::default();
    f.slice["PartitionMapPartitionOffset"] = json!(524288);
    assert_ne!(f.scan().unwrap()[0].device, first.device);
    for (field, bad) in [
        ("Bootable", json!(true)),
        ("Internal", json!(true)),
        ("SystemImage", json!(true)),
        ("OSInternalMedia", json!(true)),
        ("WritableMedia", json!(false)),
        ("RAIDSlice", json!(true)),
        ("RAIDMaster", json!(true)),
        ("WholeDisk", json!(true)),
        ("ParentWholeDisk", json!("disk3")),
        ("PartitionMapPartition", json!(false)),
        ("MountPoint", json!("")),
        ("PartitionMapPartitionOffset", json!(0)),
        ("PartitionMapPartitionOffset", json!(513)),
        ("PartitionMapPartitionOffset", json!(2097664)),
        ("PartitionMapPartitionOffset", json!(u64::MAX - 511)),
    ] {
        let mut f = Fixture::default();
        f.slice[field] = bad;
        assert!(f.scan().unwrap().is_empty(), "{field}");
    }
    let mut f = Fixture::default();
    f.slice
        .as_object_mut()
        .unwrap()
        .remove("PartitionMapPartitionOffset");
    assert!(f.scan().unwrap().is_empty());
    let mut f = Fixture::default();
    let overlap = f.part().clone();
    f.disk()["Partitions"].as_array_mut().unwrap().push(overlap);
    assert!(f.scan().unwrap().is_empty());
}

#[test]
fn hardware_evidence_cannot_be_borrowed_from_a_hub_or_forged_path() {
    for s in [
        "disk",
        "disk7s",
        "disk7//",
        "disk7s1s",
        "/dev/disk7",
        "disk7s9../disk0",
        "disk-1",
        "disk🔑",
    ] {
        assert_eq!(whole(s), None);
    }
    assert_eq!(whole("disk77s1s3"), Some("disk77"));
    let mut f = Fixture::default();
    f.usb().as_object_mut().unwrap().remove("USB Serial Number");
    assert!(f.scan().unwrap().is_empty());
    let mut f = Fixture::default();
    f.usb().as_object_mut().unwrap().remove("IOObjectClass");
    assert!(f.scan().unwrap().is_empty());
    for (key, bad) in [
        ("USB Serial Number", json!("")),
        ("USB Serial Number", json!("X\nID")),
        ("locationID", json!(0)),
        ("IORegistryEntryID", json!(0)),
    ] {
        let mut f = Fixture::default();
        f.usb()[key] = bad;
        assert!(f.scan().unwrap().is_empty(), "{key}");
    }
    for (key, bad) in [
        ("Size", json!(0)),
        ("Size", json!(4096)),
        ("Size", json!(4097)),
        ("Whole", json!(false)),
        ("Writable", json!(false)),
        ("Ejectable", json!(false)),
        ("Removable", json!(false)),
        ("Preferred Block Size", json!(4096)),
        ("BSD Major", json!(0)),
        ("BSD Minor", json!(1 << 24)),
        ("IORegistryEntryID", json!(0)),
        ("BSD Name", json!("disk7s1")),
        ("BSD Name", json!("disk6")),
        ("BSD Name", json!("disk1/../../abc")),
    ] {
        let mut f = Fixture::default();
        f.media()[key] = bad;
        assert!(f.scan().unwrap().is_empty(), "{key}");
    }
    let mut f = Fixture::default();
    let copy = f.registry[0].clone();
    f.registry.as_array_mut().unwrap().push(copy);
    assert!(f.scan().unwrap().is_empty());
    // Distinct handles and slots with an identical serial are still ambiguous.
    f.media()["BSD Name"] = json!("disk9");
    f.media()["IORegistryEntryID"] = json!(1000);
    f.media()["BSD Minor"] = json!(28);
    f.usb()["IORegistryEntryID"] = json!(1024);
    assert!(f.scan().unwrap().is_empty());
    f.usb()["USB Serial Number"] = json!("A30009XY");
    assert!(f.scan().unwrap().is_empty());
    f.usb()["locationID"] = json!(777);
    assert_eq!(f.scan().unwrap().len(), 1);
    f.media()["BSD Minor"] = json!(27);
    assert!(f.scan().unwrap().is_empty());
    f.media()["BSD Minor"] = json!(28);
    f.media()["IORegistryEntryID"] = json!(4294969901u64);
    assert!(f.scan().unwrap().is_empty());
    f.media()["IORegistryEntryID"] = json!(1000);
    f.usb()["IORegistryEntryID"] = json!(4294969900u64);
    assert!(f.scan().unwrap().is_empty());
}

#[test]
fn protect_every_store_for_boot_swap_and_source_paths() {
    let f = Fixture::default();
    assert!(f.excluding("disk7s1").unwrap().is_empty());
    assert!(f.excluding("disk7").unwrap().is_empty());
    assert!(f.excluding("disk11s1").is_err());
    assert!(f.excluding("nfs").is_err());
    for system in [
        "/",
        "/private/var/vm",
        "/System/Volumes/Data",
        "/System/Volumes/VM",
        "/System/Volumes/Preboot",
    ] {
        let found = inventory(
            &[],
            |p, a| f.read(p, a),
            |p| {
                Ok(if p == Path::new(system) {
                    "disk7s1"
                } else {
                    "disk3s1s1"
                }
                .to_owned())
            },
        )
        .unwrap();
        assert!(found.is_empty());
    }
    let mut f = Fixture::user_apfs();
    assert!(f.excluding("disk8s1s9").unwrap().is_empty());
    assert!(f.excluding("disk8").unwrap().is_empty());
    f.apfs["Containers"][1]["Fusion"] = json!(true);
    assert!(f.scan().unwrap().is_empty());
    f.apfs["Containers"][1]["Fusion"] = json!(false);
    f.apfs["Containers"][1]["PhysicalStores"]
        .as_array_mut()
        .unwrap()
        .push(json!({"DeviceIdentifier":"disk0s3"}));
    assert!(f.scan().unwrap().is_empty());
    f = Fixture::user_apfs();
    for role in ["System", "Preboot", "VM", "Recovery", "Backup"] {
        f.apfs["Containers"][1]["Volumes"][0]["Roles"] = json!([role]);
        assert!(f.scan().unwrap().is_empty());
    }
    f.apfs["Containers"][1]["Volumes"][0]["Roles"] = json!([]);
    f.apfs["Containers"][1]["Volumes"][0]["Locked"] = json!(true);
    assert!(f.scan().unwrap().is_empty());
}

#[test]
fn check_live_apfs_mounts_and_reject_incomplete_topology() {
    let mut f = Fixture::user_apfs();
    let first = f.scan().unwrap().remove(0);
    assert_eq!(first.device.volumes, ["Workshop"]);
    assert!(!first.mounted);
    f.mounts["AllDisksAndPartitions"][0]["APFSVolumes"][0]["MountPoint"] =
        json!("/Volumes/Workshop");
    assert!(f.scan().unwrap()[0].mounted);
    f = Fixture::user_apfs();
    f.mounts["AllDisksAndPartitions"][0]["APFSVolumes"][0]["MountedSnapshots"] = json!([{}]);
    assert!(f.scan().unwrap()[0].mounted);
    f.mounts["AllDisksAndPartitions"][0]["APFSVolumes"][0]["VolumeUUID"] = json!("OTHER");
    assert!(f.scan().is_err());
    f = Fixture::user_apfs();
    f.mounts["AllDisksAndPartitions"][0]["APFSVolumes"][0]["OSInternal"] = json!(true);
    assert!(f.scan().is_err());
    f.mounts["AllDisksAndPartitions"][0]["APFSVolumes"] = json!([]);
    assert!(f.scan().is_err());
    f.mounts["AllDisksAndPartitions"] = json!([]);
    assert!(f.scan().is_err());
    f = Fixture::user_apfs();
    f.apfs["Containers"][1]["Volumes"][0]["DeviceIdentifier"] = json!("disk9s3");
    assert!(f.scan().unwrap().is_empty());
    f = Fixture::user_apfs();
    f.part()["Content"] = json!("Microsoft Basic Data");
    f.slice["Content"] = json!("Microsoft Basic Data");
    assert!(f.scan().unwrap().is_empty());
    f.apfs["Containers"][1]["PhysicalStores"][0]["DeviceIdentifier"] = json!("disk7s9");
    assert!(f.scan().unwrap().is_empty());
    f.apfs["Containers"][1]["ContainerReference"] = json!("disk3");
    assert!(f.scan().is_err());
    f = Fixture::user_apfs();
    let volume = f.apfs["Containers"][1]["Volumes"][0].clone();
    f.apfs["Containers"][1]["Volumes"]
        .as_array_mut()
        .unwrap()
        .push(volume);
    assert!(f.scan().is_err());
    f = Fixture::default();
    f.physical["WholeDisks"][1] = json!("disk0");
    assert!(f.scan().is_err());
    f = Fixture::default();
    f.apfs["Containers"][0]["PhysicalStores"][0]["DeviceIdentifier"] = json!("disk12s1");
    assert!(f.scan().is_err());
    f.apfs["Containers"][0]["PhysicalStores"] = json!([]);
    assert!(f.scan().is_err());
}

#[test]
fn fail_closed_on_inventory_failure() {
    let disconnected = Fixture {
        registry: Json::Null,
        ..Fixture::default()
    };
    assert!(disconnected.scan().unwrap().is_empty());
    assert!(inventory(&[], |_, _| Ok(b"invalid".to_vec()), |_| unreachable!()).is_err());
    assert!(inventory(&[], |_, _| anyhow::bail!("read error"), |_| unreachable!()).is_err());
    let f = Fixture::default();
    assert!(
        inventory(
            &[],
            |p, a| f.read(p, a),
            |_| anyhow::bail!("unknown source")
        )
        .is_err()
    );
}

#[derive(Clone, Default)]
struct Steps(Rc<RefCell<Vec<&'static str>>>);
impl Steps {
    fn push(&self, step: &'static str) {
        self.0.borrow_mut().push(step);
    }
}

struct Guard(Steps, &'static str);
impl Guard {
    fn step(&self, step: &'static str) -> Result<()> {
        self.0.push(step);
        ensure!(self.1 != step, "injected failure");
        Ok(())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.push("release");
    }
}
impl Ownership for Guard {
    fn unmount(&self) -> Result<()> {
        self.step("unmount")
    }
    fn open(&self, usb: &Usb) -> Result<File> {
        self.step("open")?;
        assert_eq!(usb.bsd, "disk7");
        Ok(tempfile::tempfile()?)
    }
    fn flush(&self, _: &File) -> Result<()> {
        self.step("flush")
    }
    fn eject(&self) -> Result<()> {
        self.step("eject")
    }
}

#[test]
fn write_only_while_claimed_and_release_on_all_paths() {
    let before = ready();
    let mut after = before.clone();
    after.mounted = false;
    let order = [
        "scan", "claim", "unmount", "rescan", "open", "write", "flush", "eject",
    ];
    for fail in order
        .into_iter()
        .chain(["none", "mounted", "changed", "ambiguous"])
    {
        let log = Steps::default();
        let mut first = true;
        let result = transfer(
            &before.device,
            || {
                let stage = if first { "scan" } else { "rescan" };
                log.push(stage);
                ensure!(fail != stage, "disappeared");
                let mut selected = if first { before.clone() } else { after.clone() };
                if !first {
                    match fail {
                        "mounted" => selected.mounted = true,
                        "changed" => selected.device.id.push('x'),
                        "ambiguous" => return Ok(vec![selected.clone(), selected]),
                        _ => {}
                    }
                }
                first = false;
                Ok(vec![selected])
            },
            |_| {
                log.push("claim");
                ensure!(fail != "claim", "busy");
                Ok(Guard(log.clone(), fail))
            },
            |_| {
                log.push("write");
                ensure!(fail != "write", "readback failed");
                Ok(())
            },
        );
        assert_eq!(result.is_ok(), fail == "none");
        let last = match fail {
            "none" => order.len(),
            "mounted" | "changed" | "ambiguous" => 4,
            _ => order.iter().position(|v| *v == fail).unwrap() + 1,
        };
        let mut expected = order[..last].to_vec();
        if last > 2 {
            expected.push("release");
        }
        assert_eq!(*log.0.borrow(), expected, "{fail}");
    }
}
