//! Disk identifiers are ephemera. Join diskutil's physical topology to the USB
//! device and IOMedia registry IDs, then confirm the live object AND the raw fd.
use crate::{Device, displayable};
use anyhow::{Context, Result, ensure};
use plist::Value;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::path::{Path, PathBuf};

const DISKUTIL: &str = "/usr/sbin/diskutil";
const IOREG: &str = "/usr/sbin/ioreg";
const SECTOR: u64 = 512;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Physical {
    whole_disks: Vec<String>,
    all_disks_and_partitions: Vec<Disk>,
}

// Only stable layout fields go into the confirmation digest. A successful
// unmount changes MountPoint, but must not change any partition or USB ID.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Disk {
    device_identifier: String,
    size: u64,
    // diskutil list omits offsets. Fill them from the per-slice info queries.
    #[serde(skip_deserializing)]
    offset: u64,
    #[serde(skip_deserializing)]
    partition_name: String,
    #[serde(skip_deserializing)]
    bootable: bool,
    #[serde(default)]
    content: String,
    #[serde(default, rename = "DiskUUID")]
    disk_uuid: String,
    #[serde(default, rename = "VolumeUUID")]
    volume_uuid: String,
    #[serde(default)]
    volume_name: String,
    #[serde(default)]
    partitions: Vec<Disk>,
    #[serde(default, skip_serializing)]
    mount_point: String,
    #[serde(default, rename = "OSInternal")]
    os_internal: bool,
}

// Restrict recognized layouts to ordinary standalone data partitions. For
// instance, never treat an unknown GPT type as an inactive single-device
// volume. It may be a RAID, LVM, ZFS or dynamic disk member.
impl Disk {
    fn linux(&self) -> bool {
        matches!(
            self.content.as_str(),
            "Linux"
                | "Linux Filesystem"
                | "Linux Filesystem Data"
                | "0FC63DAF-8483-4772-8E79-3D69D8477DE4"
        )
    }

    fn supported(&self, is_whole: bool) -> bool {
        match self.content.as_str() {
            "GUID_partition_scheme" | "FDisk_partition_scheme" => is_whole,
            "" => is_whole && self.partitions.is_empty(),
            "EFI"
            | "DOS_FAT_12"
            | "DOS_FAT_16"
            | "DOS_FAT_32"
            | "Windows_FAT_32"
            | "Windows_NTFS"
            | "Microsoft Basic Data"
            | "Apple_HFS"
            | "Apple_APFS" => self.partitions.is_empty(),
            _ => self.linux() && self.partitions.is_empty(),
        }
    }

    // macOS may mark an inactive EFI slice as bootable. Recognize runfob's
    // exact GPT prefix and types for a rewrite. This never overrides a
    // protected backing disk, active boot store, or a non-EFI bootable slice.
    fn runfob_layout(&self) -> bool {
        let prefix = ["RUNFOB_EFI", "RUNFOB_OS", "RUNFOB_META", "RUNFOB_VAULT"];
        self.content == "GUID_partition_scheme"
            && self
                .partitions
                .iter()
                .take(prefix.len())
                .map(|p| p.partition_name.as_str())
                .eq(prefix)
            && self.partitions[0].content == "EFI"
            && self.partitions[1..]
                .iter()
                .all(|p| p.linux() && !p.bootable)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Apfs {
    containers: Vec<Container>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Container {
    container_reference: String,
    #[serde(rename = "APFSContainerUUID")]
    uuid: String,
    fusion: bool,
    physical_stores: Vec<Store>,
    volumes: Vec<Volume>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Store {
    device_identifier: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Volume {
    device_identifier: String,
    #[serde(rename = "APFSVolumeUUID")]
    uuid: String,
    name: String,
    roles: Vec<String>,
    locked: bool,
}

// "diskutil apfs list" supplies roles and stores but omits current mount
// points. Ask the separate volume listing for each eligible APFS container.
fn apfs_busy(read: &impl Fn(&str, &[&str]) -> Result<Vec<u8>>, c: &Container) -> Result<bool> {
    #[derive(Deserialize)]
    struct Listing {
        #[serde(rename = "AllDisksAndPartitions")]
        disks: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        #[serde(rename = "DeviceIdentifier")]
        bsd: String,
        #[serde(rename = "APFSVolumes")]
        volumes: Vec<Mount>,
    }
    #[derive(Deserialize)]
    struct Mount {
        #[serde(rename = "DeviceIdentifier")]
        bsd: String,
        #[serde(rename = "VolumeUUID")]
        uuid: String,
        #[serde(rename = "OSInternal")]
        os_internal: bool,
        #[serde(default, rename = "MountPoint")]
        path: String,
        #[serde(default, rename = "MountedSnapshots")]
        snapshots: Vec<Value>,
    }
    let bytes = read(DISKUTIL, &["list", "-plist", &c.container_reference])?;
    let listing: Listing = plist::from_bytes(&bytes)?;
    let [entry] = listing.disks.as_slice() else {
        anyhow::bail!("Cannot verify APFS mounts");
    };
    ensure!(
        entry.bsd == c.container_reference
            && entry.volumes.len() == c.volumes.len()
            && entry
                .volumes
                .iter()
                .all(|v| !v.os_internal && whole(&v.bsd) == Some(entry.bsd.as_str()))
            && c.volumes.iter().all(|v| entry
                .volumes
                .iter()
                .filter(|m| m.bsd == v.device_identifier && m.uuid == v.uuid)
                .count()
                == 1),
        "APFS volumes changed during discovery"
    );
    Ok(entry
        .volumes
        .iter()
        .any(|m| !m.path.is_empty() || !m.snapshots.is_empty()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskInfo {
    device_identifier: String,
    parent_whole_disk: String,
    device_node: String,
    media_name: String,
    content: String,
    bus_protocol: String,
    virtual_or_physical: Option<String>,
    whole_disk: bool,
    partition_map_partition: bool,
    partition_map_partition_offset: Option<u64>,
    mount_point: String,
    internal: bool,
    ejectable: bool,
    removable_media: bool,
    writable_media: bool,
    system_image: bool,
    bootable: bool,
    #[serde(rename = "OSInternalMedia")]
    os_internal_media: bool,
    #[serde(rename = "RAIDMaster")]
    raid_master: bool,
    #[serde(rename = "RAIDSlice")]
    raid_slice: bool,
    device_block_size: u64,
    size: u64,
    total_size: u64,
    #[serde(rename = "IOKitSize")]
    io_kit_size: u64,
}

impl DiskInfo {
    fn agrees(&self, disk: &Disk, parent: &str) -> bool {
        let is_whole = parent == disk.device_identifier;
        self.device_identifier == disk.device_identifier
            && self.parent_whole_disk == parent
            && self.device_node == format!("/dev/{}", disk.device_identifier)
            && self.content == disk.content
            && self.whole_disk == is_whole
            && self.partition_map_partition != is_whole
            && self.mount_point == disk.mount_point
            && !self.internal
            && self.bus_protocol == "USB"
            // Some macOS releases return "Unknown" even for physical media.
            // Independent physical listing and USB ancestry remain mandatory.
            // Only whole disks have VirtualOrPhysical in diskutil info.
            && match self.virtual_or_physical.as_deref() {
                Some("Physical" | "Unknown") => true,
                None => !is_whole,
                _ => false,
            }
            && self.ejectable
            && self.removable_media
            && self.writable_media
            && !self.system_image
            && !self.os_internal_media
            && !self.raid_master
            && !self.raid_slice
            && self.device_block_size == SECTOR
            && self.size == disk.size
            && self.total_size == disk.size
            && self.io_kit_size == disk.size
            && (!is_whole || displayable(&self.media_name))
    }
}

// Bootable is a property of each slice. It may be false on the whole disk
// even if a partition on that disk contains a macOS installation.
fn inspect_partitions(
    read: &impl Fn(&str, &[&str]) -> Result<Vec<u8>>,
    disk: &mut Disk,
) -> Result<bool> {
    let prefix = format!("{}s", disk.device_identifier);
    let mut ranges = Vec::new();
    for p in &mut disk.partitions {
        let bsd = &p.device_identifier;
        if !bsd.strip_prefix(&prefix).is_some_and(decimal)
            || !p.partitions.is_empty()
            || p.size == 0
            || !p.size.is_multiple_of(SECTOR)
        {
            return Ok(false);
        }
        let info: DiskInfo = plist::from_bytes(&read(DISKUTIL, &["info", "-plist", bsd])?)?;
        let Some(start) = info.partition_map_partition_offset else {
            return Ok(false);
        };
        if !info.agrees(p, &disk.device_identifier)
            || start == 0
            || !start.is_multiple_of(SECTOR)
            || start.checked_add(p.size).is_none_or(|end| end > disk.size)
        {
            return Ok(false);
        }
        p.offset = start;
        p.partition_name = info.media_name;
        p.bootable = info.bootable;
        ranges.push((start, start + p.size));
    }
    ranges.sort_unstable();
    Ok(ranges.windows(2).all(|pair| pair[0].1 <= pair[1].0))
}

fn decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn whole(bsd: &str) -> Option<&str> {
    let mut parts = bsd.strip_prefix("disk")?.split('s');
    let unit = parts.next()?;
    (decimal(unit) && parts.all(decimal)).then_some(&bsd[..4 + unit.len()])
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct Usb {
    serial: String,
    location: u64,
    device_id: u64,
    media_id: u64,
    rdev: u64,
    bsd: String,
    size: u64,
}

/// A USB hub can have its own serial. Never inherit that serial across the
/// next USB device boundary, even when a leaf device has no serial at all.
fn usb_media(tree: &Value, parent: Option<&Value>, out: &mut Vec<Usb>) {
    let prop = |key| tree.as_dictionary()?.get(key);
    let Some(class) = prop("IOObjectClass").and_then(Value::as_string) else {
        return;
    };
    let parent = if class.ends_with("USBHostDevice")
        || class.ends_with("USBDevice")
        || prop("bDeviceClass").is_some()
    {
        Some(tree)
    } else {
        parent
    };
    if class == "IOMedia"
        && let Some(device) = parent
    {
        let media = || {
            let device = device.as_dictionary()?;
            let serial = device.get("USB Serial Number")?.as_string()?.trim();
            let device_id = device.get("IORegistryEntryID")?.as_unsigned_integer()?;
            let location = device.get("locationID")?.as_unsigned_integer()?;
            let media_id = prop("IORegistryEntryID")?.as_unsigned_integer()?;
            let major = prop("BSD Major")?.as_unsigned_integer()?;
            let minor = prop("BSD Minor")?.as_unsigned_integer()?;
            let bsd = prop("BSD Name")?.as_string()?;
            let size = prop("Size")?.as_unsigned_integer()?;
            (prop("Whole")?.as_boolean()?
                && prop("Writable")?.as_boolean()?
                && prop("Ejectable")?.as_boolean()?
                && prop("Removable")?.as_boolean()?
                && prop("Preferred Block Size")?.as_unsigned_integer()? == SECTOR
                && size > 0
                && size.is_multiple_of(SECTOR)
                && whole(bsd)? == bsd
                && (1..=255).contains(&major)
                && minor < (1 << 24)
                && device_id != 0
                && media_id != 0
                && location != 0
                && displayable(serial)
                && serial.is_ascii())
            .then(|| Usb {
                serial: serial.to_owned(),
                location,
                device_id,
                media_id,
                rdev: (major << 24) | minor,
                bsd: bsd.to_owned(),
                size,
            })
        };
        if let Some(usb) = media() {
            out.push(usb);
        }
    }
    if let Some(children) = prop("IORegistryEntryChildren").and_then(Value::as_array) {
        for child in children {
            usb_media(child, parent, out);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    device: Device,
    usb: Usb,
    mounted: bool,
}

fn protected_disks(physical: &Physical, apfs: &Apfs, paths: &[String]) -> Result<BTreeSet<String>> {
    let mut excluded = BTreeSet::new();
    let disks: BTreeSet<_> = physical.whole_disks.iter().map(String::as_str).collect();
    ensure!(
        disks.len() == physical.whole_disks.len()
            && disks.len() == physical.all_disks_and_partitions.len()
            && disks.iter().all(|d| whole(d) == Some(*d)
                && physical
                    .all_disks_and_partitions
                    .iter()
                    .filter(|x| x.device_identifier == *d)
                    .count()
                    == 1),
        "Ambiguous physical disk inventory"
    );
    let mut containers = BTreeSet::new();
    let mut volume_ids = BTreeSet::new();
    let mut volume_uuids = BTreeSet::new();
    for c in &apfs.containers {
        let id = c.container_reference.as_str();
        ensure!(
            whole(id) == Some(id)
                && containers.insert(id)
                && !c.uuid.is_empty()
                && !disks.contains(id)
                && !c.physical_stores.is_empty()
                && c.volumes.iter().all(|v| {
                    !v.uuid.is_empty()
                        && volume_ids.insert(&v.device_identifier)
                        && volume_uuids.insert(&v.uuid)
                }),
            "Ambiguous APFS container ancestry"
        );
        for s in &c.physical_stores {
            let bsd = whole(&s.device_identifier).context("Invalid APFS store")?;
            if c.fusion
                || c.physical_stores.len() != 1
                || c.volumes.iter().any(|v| !v.roles.is_empty() || v.locked)
            {
                excluded.insert(bsd.to_owned());
            }
        }
    }
    for path in paths {
        let bsd = whole(path).context("Cannot identify a system or source volume")?;
        if disks.contains(bsd) {
            excluded.insert(bsd.to_owned());
        } else {
            // A boot snapshot can be diskNsMsK. Resolve the entire synthesized
            // container, not just its default volume or designated store.
            let c = apfs
                .containers
                .iter()
                .find(|c| c.container_reference == bsd)
                .context("Cannot prove physical ancestry of a system or source disk")?;
            for s in &c.physical_stores {
                let bsd = whole(&s.device_identifier).context("Invalid backing store")?;
                ensure!(
                    disks.contains(bsd),
                    "Unsupported nested system or source disk"
                );
                excluded.insert(bsd.to_owned());
            }
        }
    }
    Ok(excluded)
}

fn candidate(disk: &Disk, info: DiskInfo, usb: &Usb, apfs: &Apfs) -> Option<Candidate> {
    let bsd = usb.bsd.as_str();
    if !info.agrees(disk, bsd)
        || usb.size != disk.size
        || ((info.bootable || disk.partitions.iter().any(|p| p.bootable)) && !disk.runfob_layout())
    {
        return None;
    }
    let mut names = vec![];
    let mut mounted = false;
    let mut containers = vec![];
    let mut seen = BTreeSet::new();
    for p in std::iter::once(disk).chain(&disk.partitions) {
        if p.os_internal
            || !seen.insert(&p.device_identifier)
            || whole(&p.device_identifier)? != bsd
            || !p.supported(p.device_identifier == bsd)
        {
            return None;
        }
        let stores: Vec<_> = apfs
            .containers
            .iter()
            .filter(|c| {
                c.physical_stores
                    .iter()
                    .any(|s| s.device_identifier == p.device_identifier)
            })
            .collect();
        if p.content == "Apple_APFS" || !stores.is_empty() {
            let [c] = stores.as_slice() else { return None };
            if p.content != "Apple_APFS" || c.fusion || c.physical_stores.len() != 1 {
                return None;
            }
            containers.push(*c);
            for v in &c.volumes {
                if whole(&v.device_identifier)? != c.container_reference
                    || v.locked
                    || !v.roles.is_empty()
                {
                    return None;
                }
                names.push(v.name.clone());
            }
        }
        mounted |= !p.mount_point.is_empty();
        if !p.volume_name.is_empty() {
            names.push(p.volume_name.clone());
        }
    }
    if apfs
        .containers
        .iter()
        .flat_map(|c| &c.physical_stores)
        .any(|s| whole(&s.device_identifier) == Some(bsd) && !seen.contains(&s.device_identifier))
        || !names.iter().all(|name| displayable(name))
    {
        return None;
    }
    let identity = serde_json::to_vec(&(usb, disk, containers)).ok()?;
    Some(Candidate {
        device: Device {
            id: format!("macos-{}", hex::encode(Sha256::digest(identity))),
            model: info.media_name,
            serial: usb.serial.clone(),
            bytes: usb.size,
            volumes: names,
        },
        usb: usb.clone(),
        mounted,
    })
}

fn inventory(
    exclude: &[PathBuf],
    read: impl Fn(&str, &[&str]) -> Result<Vec<u8>>,
    backing: impl Fn(&Path) -> Result<String>,
) -> Result<Vec<Candidate>> {
    let registry = read(IOREG, &["-a", "-r", "-c", "IOUSBHostDevice", "-w", "0"])?;
    if registry.is_empty() {
        return Ok(vec![]); // ioreg emits no plist when the class has no instances.
    }
    let mut usb = vec![];
    for root in plist::from_bytes::<Vec<Value>>(&registry)? {
        usb_media(&root, None, &mut usb);
    }
    let mut physical: Physical =
        plist::from_bytes(&read(DISKUTIL, &["list", "-plist", "physical"])?)?;
    let apfs: Apfs = plist::from_bytes(&read(DISKUTIL, &["apfs", "list", "-plist"])?)?;
    let protected = [
        "/",
        "/private/var/vm",
        "/System/Volumes/Data",
        "/System/Volumes/VM",
        "/System/Volumes/Preboot",
    ]
    .map(Path::new)
    .into_iter()
    .chain(exclude.iter().map(PathBuf::as_path))
    .map(backing)
    .collect::<Result<Vec<_>>>()?;
    let blocked = protected_disks(&physical, &apfs, &protected)?;
    let mut found = vec![];
    for u in &usb {
        if blocked.contains(&u.bsd)
            || usb
                .iter()
                .filter(|v| {
                    v.bsd == u.bsd
                        || v.serial.eq_ignore_ascii_case(&u.serial)
                        || v.location == u.location
                        || v.rdev == u.rdev
                        || v.media_id == u.media_id
                        || v.device_id == u.device_id
                })
                .count()
                != 1
        {
            continue;
        }
        let Some(disk) = physical
            .all_disks_and_partitions
            .iter_mut()
            .find(|d| d.device_identifier == u.bsd)
        else {
            continue;
        };
        if !inspect_partitions(&read, disk)? {
            continue;
        }
        let info = read(DISKUTIL, &["info", "-plist", &u.bsd])?;
        let info: DiskInfo = plist::from_bytes(&info)?;
        disk.bootable = info.bootable;
        if let Some(mut ready) = candidate(disk, info, u, &apfs) {
            for c in &apfs.containers {
                if c.physical_stores
                    .iter()
                    .any(|s| whole(&s.device_identifier) == Some(u.bsd.as_str()))
                {
                    ready.mounted |= apfs_busy(&read, c)?;
                }
            }
            found.push(ready);
        }
    }
    Ok(found)
}

trait Ownership {
    fn unmount(&self) -> Result<()>;
    fn open(&self, usb: &Usb) -> Result<File>;
    fn flush(&self, file: &File) -> Result<()>;
    fn eject(&self) -> Result<()>;
}

fn transfer<L: Ownership>(
    device: &Device,
    mut scan: impl FnMut() -> Result<Vec<Candidate>>,
    claim: impl FnOnce(&Usb) -> Result<L>,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    let mut selected = || {
        let all = scan()?;
        let devices = all.iter().map(|c| c.device.clone()).collect::<Vec<_>>();
        ensure!(
            crate::unique(&devices).contains(device),
            "USB selection is no longer unique or valid"
        );
        all.into_iter()
            .find(|c| c.device == *device)
            .context("USB drive disappeared")
    };
    let before = selected()?;
    let owner = claim(&before.usb)?;
    owner.unmount()?;
    let after = selected()?;
    ensure!(
        !after.mounted && before.usb == after.usb,
        "Drive changed or is still mounted"
    );
    let mut file = owner.open(&after.usb)?;
    write(&mut file)?;
    owner.flush(&file)?;
    // Disk Arbitration cannot eject a device while our exclusive raw fd is open.
    // Keep the claim alive until eject completes, including its response.
    drop(file);
    owner
        .eject()
        .context("USB verified but ejection failed. Eject manually before removal")
}

#[cfg(target_os = "macos")]
pub(crate) use native::{discover, operate};

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::collections::BTreeMap;
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::fs::OpenOptions;
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
    use std::process::Command;
    use std::ptr::null;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError, mpsc};
    use std::time::Duration;

    fn read(path: &str, args: &[&str]) -> Result<Vec<u8>> {
        // Only absolute system binaries and validated BSD names reach this
        // process. Never let a privileged subprocess find a user-supplied tool.
        let output = Command::new(path)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .output()
            .with_context(|| format!("Cannot run {path}"))?;
        ensure!(
            output.status.success(),
            "{path} could not read the disk inventory"
        );
        Ok(output.stdout)
    }

    fn backing(path: &Path) -> Result<String> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        let mut data = MaybeUninit::<libc::statfs>::zeroed();
        // SAFETY: name is NUL terminated. statfs initializes data on success.
        if unsafe { libc::statfs(name.as_ptr(), data.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: statfs succeeded. Inspect only the bounded source array.
        let source = unsafe { data.assume_init() }.f_mntfromname;
        let bytes = source.map(|v| v as u8);
        let name = CStr::from_bytes_until_nul(&bytes)?.to_str()?;
        Ok(name
            .strip_prefix("/dev/")
            .context("Unsupported system or source filesystem")?
            .to_owned())
    }

    // Keep unit tests isolated from physical devices even through the public
    // crate entry points. The system bindings are fixed at compile time.
    #[cfg(not(test))]
    use SYSTEM as API;
    #[cfg(test)]
    use tests::MOCK as API;

    pub(crate) fn discover(exclude: &[PathBuf]) -> Result<Vec<Device>> {
        Ok(inventory(exclude, API.read, API.backing)?
            .into_iter()
            .map(|c| c.device)
            .collect())
    }

    pub(crate) fn operate(
        device: &Device,
        exclude: &[PathBuf],
        write: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        transfer(
            device,
            || inventory(exclude, API.read, API.backing),
            |usb| Claim::new(usb, &API),
            write,
        )
    }

    type Ref = *const c_void;
    type Callback = extern "C" fn(Ref, Ref, Ref);
    type Release = extern "C" fn(Ref, Ref) -> Ref;
    type Request = unsafe extern "C" fn(Ref, u32, Callback, Ref);
    type Geometry = (u64, u32, u64, u32);
    // DiskArbitration.framework/Headers/{DiskArbitration,DADissenter}.h
    const UNMOUNT_WHOLE: u32 = 1; // deliberately excludes kDADiskUnmountOptionForce
    const NOT_MOUNTED: u32 = 0xf8da_0007;

    #[link(name = "DiskArbitration", kind = "framework")]
    unsafe extern "C" {
        fn DASessionCreate(allocator: Ref) -> Ref;
        fn DASessionSetDispatchQueue(session: Ref, queue: Ref);
        fn DADiskCreateFromBSDName(allocator: Ref, session: Ref, name: *const c_char) -> Ref;
        fn DADiskCopyIOMedia(disk: Ref) -> u32;
        fn DADiskIsClaimed(disk: Ref) -> u8;
        fn DADiskClaim(
            disk: Ref,
            options: u32,
            release: Option<Release>,
            release_ctx: Ref,
            callback: Callback,
            context: Ref,
        );
        fn DADiskUnclaim(disk: Ref);
        fn DADiskUnmount(disk: Ref, options: u32, callback: Callback, context: Ref);
        fn DADiskEject(disk: Ref, options: u32, callback: Callback, context: Ref);
        fn DADissenterGetStatus(dissenter: Ref) -> i32;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
        fn IOObjectRelease(entry: u32) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: Ref);
    }
    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attributes: Ref) -> Ref;
        fn dispatch_release(queue: Ref);
    }

    // Isolate device operations from policy and allow the native transaction
    // to be exercised with inert handles in CI. No test claims an actual disk.
    struct Api {
        read: fn(&str, &[&str]) -> Result<Vec<u8>>,
        backing: fn(&Path) -> Result<String>,
        claim_timeout: Duration,
        action_timeout: Duration,
        session: unsafe extern "C" fn(Ref) -> Ref,
        queue: unsafe extern "C" fn(*const c_char, Ref) -> Ref,
        schedule: unsafe extern "C" fn(Ref, Ref),
        create: unsafe extern "C" fn(Ref, Ref, *const c_char) -> Ref,
        copy_media: unsafe extern "C" fn(Ref) -> u32,
        registry: unsafe extern "C" fn(u32, *mut u64) -> i32,
        release_media: unsafe extern "C" fn(u32) -> i32,
        is_claimed: unsafe extern "C" fn(Ref) -> u8,
        claim: unsafe extern "C" fn(Ref, u32, Option<Release>, Ref, Callback, Ref),
        unclaim: unsafe extern "C" fn(Ref),
        unmount: Request,
        eject: Request,
        release: unsafe extern "C" fn(Ref),
        open: fn(&str) -> io::Result<File>,
        node: fn(&File) -> io::Result<(bool, u64)>,
        control: unsafe fn(&File, libc::c_ulong, *mut c_void) -> i32,
    }

    const SYSTEM: Api = Api {
        read,
        backing,
        claim_timeout: Duration::from_secs(30),
        action_timeout: Duration::from_secs(60),
        session: DASessionCreate,
        queue: dispatch_queue_create,
        schedule: DASessionSetDispatchQueue,
        create: DADiskCreateFromBSDName,
        copy_media: DADiskCopyIOMedia,
        registry: IORegistryEntryGetRegistryEntryID,
        release_media: IOObjectRelease,
        is_claimed: DADiskIsClaimed,
        claim: DADiskClaim,
        unclaim: DADiskUnclaim,
        unmount: DADiskUnmount,
        eject: DADiskEject,
        release: CFRelease,
        open: open_raw,
        node,
        control,
    };

    // IOStorageFamily maps O_EXLOCK to kIOStorageAccessExclusiveLock across
    // raw and buffered opens. O_NONBLOCK rejects contention rather than waiting.
    fn open_raw(path: &str) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_EXLOCK | libc::O_NONBLOCK)
            .open(path)
    }

    fn node(file: &File) -> io::Result<(bool, u64)> {
        let metadata = file.metadata()?;
        Ok((metadata.file_type().is_char_device(), metadata.rdev()))
    }

    unsafe fn control(file: &File, request: libc::c_ulong, data: *mut c_void) -> i32 {
        // SAFETY: the caller supplies the ABI payload for this exact request.
        unsafe { libc::ioctl(file.as_raw_fd(), request, data) }
    }

    // Darwin sys/disk.h. Bind the exact _IOR payload widths, including count.
    fn geometry(api: &Api, file: &File) -> Result<Geometry> {
        let (raw, rdev) = (api.node)(file)?;
        ensure!(raw, "Not a raw device");
        let (mut sector, mut count, mut writable) = (0u32, 0u64, 0u32);
        // SAFETY: file is live. Each request's destination is an initialized
        // value of the size and alignment required by the Darwin disk ABI.
        if unsafe {
            (api.control)(file, 0x4004_6418, (&raw mut sector).cast()) != 0 // DKIOCGETBLOCKSIZE
                || (api.control)(file, 0x4008_6419, (&raw mut count).cast()) != 0 // DKIOCGETBLOCKCOUNT
                || (api.control)(file, 0x4004_641d, (&raw mut writable).cast()) != 0 // DKIOCISWRITABLE
        } {
            return Err(io::Error::last_os_error().into());
        }
        Ok((rdev, sector, count, writable))
    }

    fn flush_media(api: &Api, file: &File) -> io::Result<()> {
        file.sync_all()?;
        // SAFETY: DKIOCSYNCHRONIZECACHE (_IO('d', 22)) takes no data pointer.
        if unsafe { (api.control)(file, 0x2000_6416, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    // A DA callback may arrive after timeout. Pass an opaque integer, never a
    // borrowed Rust address. A stale completion therefore cannot access freed
    // state, nor can it authorize a later request.
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    static REPLIES: Mutex<BTreeMap<usize, mpsc::Sender<u32>>> = Mutex::new(BTreeMap::new());

    extern "C" fn completed(_: Ref, dissenter: Ref, context: Ref) {
        let status = if dissenter.is_null() {
            0
        } else {
            // SAFETY: DA owns the non-null dissenter until this callback returns.
            unsafe { DADissenterGetStatus(dissenter) as u32 }
        };
        if let Some(tx) = REPLIES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(context as usize))
        {
            let _ = tx.send(status);
        }
    }

    fn response(timeout: Duration, launch: impl FnOnce(Callback, Ref)) -> Result<u32> {
        let key = NEXT.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        REPLIES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, tx);
        launch(completed, key as Ref);
        let reply = rx.recv_timeout(timeout);
        REPLIES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key);
        reply.context("Timed out waiting for Disk Arbitration")
    }

    struct Claim<'a> {
        api: &'a Api,
        session: Ref,
        queue: Ref,
        disk: Ref,
        media_id: u64,
        owned: bool,
    }

    impl<'a> Claim<'a> {
        fn new(usb: &Usb, api: &'a Api) -> Result<Self> {
            let name = CString::new(usb.bsd.as_str())?;
            // Every non-null create result is immediately owned by the guard.
            let mut guard = Self {
                api,
                // SAFETY: null selects the default allocator.
                session: unsafe { (api.session)(null()) },
                queue: null(),
                disk: null(),
                media_id: usb.media_id,
                owned: false,
            };
            ensure!(!guard.session.is_null(), "Cannot start Disk Arbitration");
            // SAFETY: the label is static and null selects a serial queue.
            guard.queue = unsafe { (api.queue)(c"farm.sandwich.runfob.disk".as_ptr(), null()) };
            ensure!(
                !guard.queue.is_null(),
                "Cannot create Disk Arbitration queue"
            );
            // SAFETY: the session and queue are owned and name is NUL-terminated.
            unsafe {
                (api.schedule)(guard.session, guard.queue);
                guard.disk = (api.create)(null(), guard.session, name.as_ptr());
            }
            ensure!(
                !guard.disk.is_null(),
                "Disk Arbitration cannot find this drive"
            );
            guard.revalidate()?;
            // SAFETY: the guard retains the disk until the callback or timeout.
            // No release callback means another client cannot take our claim.
            let status = response(api.claim_timeout, |cb, ctx| unsafe {
                (api.claim)(guard.disk, 0, None, null(), cb, ctx);
            })?;
            ensure!(status == 0, "Disk claim refused ({status:#x})");
            guard.owned = true;
            guard.revalidate()?;
            Ok(guard)
        }

        fn revalidate(&self) -> Result<()> {
            let mut current = 0u64;
            // SAFETY: this guard owns a non-null DADisk. Each successful Copy
            // retains one IOKit service, released even when the ID query fails.
            unsafe {
                let media = (self.api.copy_media)(self.disk);
                ensure!(media != 0, "USB media disconnected");
                let status = (self.api.registry)(media, &mut current);
                (self.api.release_media)(media);
                ensure!(
                    status == 0 && current == self.media_id,
                    "USB device replaced"
                );
                ensure!(
                    ((self.api.is_claimed)(self.disk) != 0) == self.owned,
                    "USB claim changed or disk is busy"
                );
            }
            Ok(())
        }
    }

    impl Ownership for Claim<'_> {
        fn unmount(&self) -> Result<()> {
            // SAFETY: callback context is an opaque token. The live claim
            // covers all volumes and remains owned through the operation.
            let status = response(self.api.action_timeout, |cb, ctx| unsafe {
                (self.api.unmount)(self.disk, UNMOUNT_WHOLE, cb, ctx);
            })?;
            ensure!(
                matches!(status, 0 | NOT_MOUNTED),
                "Close files on this drive and retry. Unmount refused ({status:#x})"
            );
            self.revalidate()
        }

        fn open(&self, usb: &Usb) -> Result<File> {
            self.revalidate()?;
            let file = (self.api.open)(&format!("/dev/r{}", usb.bsd))
                .context("Cannot exclusively open the USB drive")?;
            let (rdev, sector, count, writable) = geometry(self.api, &file)?;
            ensure!(
                rdev == usb.rdev
                    && u64::from(sector) == SECTOR
                    && count == usb.size / SECTOR
                    && writable == 1,
                "The opened USB handle has changed identity, geometry or access"
            );
            self.revalidate()?;
            Ok(file)
        }

        fn flush(&self, file: &File) -> Result<()> {
            flush_media(self.api, file).context("USB cache flush failed")
        }

        fn eject(&self) -> Result<()> {
            self.revalidate()?;
            // SAFETY: default eject options, same retained disk and callback token.
            let status = response(self.api.action_timeout, |cb, ctx| unsafe {
                (self.api.eject)(self.disk, 0, cb, ctx);
            })?;
            ensure!(status == 0, "Ejection refused ({status:#x})");
            Ok(())
        }
    }

    impl Drop for Claim<'_> {
        fn drop(&mut self) {
            // SAFETY: every handle is either null or uniquely owned. Unclaim
            // only after a successful claim, including on early returns.
            unsafe {
                if self.owned {
                    (self.api.unclaim)(self.disk);
                }
                if !self.disk.is_null() {
                    (self.api.release)(self.disk);
                }
                if !self.session.is_null() {
                    (self.api.schedule)(self.session, null());
                    (self.api.release)(self.session);
                }
                if !self.queue.is_null() {
                    dispatch_release(self.queue);
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/macos/darwin.rs"
        ));
    }
}

#[cfg(test)]
#[path = "../tests/fixtures/macos/policy.rs"]
mod tests;
