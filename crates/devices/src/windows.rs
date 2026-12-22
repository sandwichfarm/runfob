//! Windows media selection. Only native inventory contributes paths or disk numbers.
//!
//! WMI supplies the disk policy and partition table. Win32 supplies a second view
//! of the volume topology, including GUID volumes with no drive letter. Raw writes
//! require another inventory and proof from the open handles. The fixture tests
//! exercise these decisions on every platform without opening any real disks.
use crate::Device;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[cfg(windows)]
pub(crate) use native::{discover, inspect_roots, operate};

const USB: u16 = 7;
const SECTOR: u32 = 512;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Disk {
    number: u32,
    path: String,
    location: Option<String>,
    unique_id: Option<String>,
    serial_number: Option<String>,
    friendly_name: String,
    size: u64,
    logical_sector_size: u32,
    physical_sector_size: u32,
    bus_type: u16,
    is_boot: bool,
    is_system: bool,
    is_read_only: bool,
    is_offline: bool,
    is_clustered: bool,
    // This advisory flag can be unset when multiple disks have EFI partitions.
    // IsBoot and IsSystem above are mandatory, as are the partition-level flags.
    boot_from_disk: Option<bool>,
    health_status: u16,
    partition_style: u16,
    number_of_partitions: u32,
    guid: Option<String>,
    signature: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Partition {
    disk_number: u32,
    partition_number: u32,
    offset: u64,
    size: u64,
    guid: Option<String>,
    gpt_type: Option<String>,
    mbr_type: Option<u16>,
    access_paths: Option<Vec<String>>,
    is_boot: bool,
    is_system: bool,
    is_read_only: bool,
    is_offline: bool,
    is_shadow_copy: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Extent {
    disk: u32,
    start: u64,
    length: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Volume {
    root: String,
    mounts: Vec<String>,
    extents: Vec<Extent>,
}

#[derive(Debug, Deserialize)]
struct Inventory {
    disks: Vec<Disk>,
    partitions: Vec<Partition>,
    volumes: Vec<Volume>,
    excluded_roots: Vec<String>,
}

#[derive(Debug)]
struct Candidate {
    device: Device,
    number: u32,
    physical_sector: u32,
    volumes: Vec<Volume>,
}

// Accept exactly the volume GUID syntax returned by FindFirst/NextVolume.
// Never turn a mount point, WMI path or the requested Device.id into an open path.
fn is_volume_root(root: &str) -> bool {
    let Some(id) = root
        .strip_prefix(r"\\?\Volume{")
        .and_then(|s| s.strip_suffix(r"}\"))
    else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn identifier(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or_default().trim()
}

fn interface_path(path: &str) -> bool {
    path.strip_prefix(r"\\?\")
        .is_some_and(|tail| !tail.trim().is_empty())
        && !path.chars().any(char::is_control)
}

// DEVPKEY_Device_LocationPaths is a UTF-16 MULTI_SZ. Accept a unique
// hardware route with a numbered USB port. An ACPI alias or a controller
// name by itself does not identify which device is attached.
fn usb_location(paths: &[u16]) -> Option<String> {
    let paths = paths.strip_suffix(&[0, 0])?;
    let mut found = None;
    for words in paths.split(|n| *n == 0) {
        let path = String::from_utf16(words).ok()?.to_ascii_uppercase();
        if path.is_empty() || path.chars().any(char::is_control) {
            return None;
        }
        let Some((controller, port)) = path.rsplit_once("#USB(") else {
            continue;
        };
        let (index, suffix) = port.split_once(')')?;
        if !suffix.is_empty() {
            let interface = suffix.strip_prefix("#USBMI(")?.strip_suffix(')')?;
            if !interface.bytes().all(|n| n.is_ascii_digit()) || interface.parse::<u16>().is_err() {
                return None;
            }
        }
        if controller.is_empty()
            || !index.bytes().all(|n| n.is_ascii_digit())
            || index.parse::<u16>().ok()? == 0
            || found.is_some()
        {
            return None;
        }
        found = Some(path);
    }
    found
}

fn eligible(disk: &Disk, all: &[Disk]) -> bool {
    let serial = identifier(&disk.serial_number);
    let unique = identifier(&disk.unique_id);
    disk.bus_type == USB
        && disk.number != u32::MAX
        && disk.logical_sector_size == SECTOR
        && matches!(disk.physical_sector_size, 512 | 4096)
        && (1..=i64::MAX as u64).contains(&disk.size)
        && disk.size.is_multiple_of(u64::from(SECTOR))
        && !disk.is_boot
        && !disk.is_system
        && !disk.is_read_only
        && !disk.is_offline
        && !disk.is_clustered
        && disk.boot_from_disk != Some(true)
        && disk.health_status == 0
        && matches!(disk.partition_style, 0..=2)
        && interface_path(&disk.path)
        && !identifier(&disk.location).is_empty()
        && !identifier(&disk.location).chars().any(char::is_control)
        && !disk.friendly_name.trim().is_empty()
        && !unique.is_empty()
        && !unique.chars().any(char::is_control)
        && !serial.is_empty()
        && serial.is_ascii()
        && !serial.chars().any(char::is_control)
        && all
            .iter()
            .filter(|other| {
                other.number == disk.number
                    || other.path.eq_ignore_ascii_case(&disk.path)
                    || identifier(&other.serial_number).eq_ignore_ascii_case(serial)
                    || identifier(&other.unique_id).eq_ignore_ascii_case(unique)
            })
            .count()
            == 1
}

fn valid_layout(disk: &Disk, parts: &[&Partition], volumes: &[Volume]) -> bool {
    if disk.number_of_partitions as usize != parts.len()
        || (disk.partition_style == 0 && !parts.is_empty())
    {
        return false;
    }
    let mut previous_end = 0;
    let mut numbers = BTreeSet::new();
    for p in parts {
        let Some(end) = p.offset.checked_add(p.size) else {
            return false;
        };
        if p.is_boot
            || p.is_system
            || p.is_read_only
            || p.is_offline
            || p.is_shadow_copy
            || p.partition_number == 0
            || !numbers.insert(p.partition_number)
            || p.offset < previous_end
            || end > disk.size
            || p.size == 0
            || !p.offset.is_multiple_of(u64::from(SECTOR))
            || !p.size.is_multiple_of(u64::from(SECTOR))
        {
            return false;
        }
        // Every reported mount or volume GUID must be accounted for. A hidden
        // partition with no volume is different from a missing volume mapping.
        for path in p.access_paths.iter().flatten() {
            if !volumes.iter().any(|v| {
                v.extents.first().is_some_and(|e| e.start == p.offset)
                    && (v.root.eq_ignore_ascii_case(path)
                        || v.mounts.iter().any(|m| m.eq_ignore_ascii_case(path)))
            }) {
                return false;
            }
        }
        previous_end = end;
    }
    let mut starts = BTreeSet::new();
    volumes.iter().all(|volume| {
        let [extent] = volume.extents.as_slice() else {
            return false;
        };
        starts.insert(extent.start)
            && extent.length > 0
            && extent.length.is_multiple_of(u64::from(SECTOR))
            && extent
                .start
                .checked_add(extent.length)
                .is_some_and(|end| end <= disk.size)
            && (parts
                .iter()
                .any(|p| p.offset == extent.start && p.size == extent.length)
                || (parts.is_empty() && extent.start == 0 && extent.length == disk.size))
    })
}

impl Inventory {
    fn candidates(mut self) -> Result<Vec<Candidate>> {
        let mut roots = BTreeSet::new();
        let mut mounts = BTreeSet::new();
        ensure!(
            !self.excluded_roots.is_empty(),
            "missing Windows system volume"
        );
        for v in &mut self.volumes {
            ensure!(
                is_volume_root(&v.root)
                    && roots.insert(v.root.to_ascii_lowercase())
                    && !v.extents.is_empty()
                    && v.mounts
                        .iter()
                        .all(|m| !m.is_empty() && mounts.insert(m.to_ascii_lowercase())),
                "ambiguous Windows volume topology"
            );
            v.mounts.sort();
        }
        for root in &self.excluded_roots {
            ensure!(
                roots.contains(&root.to_ascii_lowercase()),
                "cannot map a protected volume to a physical disk"
            );
        }
        for p in &mut self.partitions {
            if let Some(paths) = p.access_paths.as_mut() {
                paths.sort();
            }
        }
        self.partitions.sort_by_key(|p| p.offset);
        self.volumes.sort_by(|a, b| a.root.cmp(&b.root));
        let mut candidates = Vec::new();
        for d in &self.disks {
            if !eligible(d, &self.disks) {
                continue;
            }
            let parts: Vec<_> = self
                .partitions
                .iter()
                .filter(|p| p.disk_number == d.number)
                .collect();
            let volumes: Vec<_> = self
                .volumes
                .iter()
                .filter(|v| v.extents.iter().any(|e| e.disk == d.number))
                .cloned()
                .collect();
            if volumes.iter().any(|v| {
                self.excluded_roots
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(&v.root))
            }) || !valid_layout(d, &parts, &volumes)
            {
                continue;
            }
            let evidence = serde_json::to_vec(&(d, &parts, &volumes))?;
            let device = Device {
                id: format!("win-{}", hex::encode(Sha256::digest(evidence))),
                model: d.friendly_name.trim().into(),
                serial: identifier(&d.serial_number).into(),
                bytes: d.size,
                volumes: volumes
                    .iter()
                    .flat_map(|v| {
                        if v.mounts.is_empty() {
                            std::slice::from_ref(&v.root)
                        } else {
                            v.mounts.as_slice()
                        }
                    })
                    .cloned()
                    .collect(),
            };
            candidates.push(Candidate {
                device,
                number: d.number,
                physical_sector: d.physical_sector_size,
                volumes,
            });
        }
        Ok(candidates)
    }
}

// A second disk may have acquired the same confirmation suffix since the
// previous inventory. Reject that collision before taking any volume locks.
fn select(candidates: Vec<Candidate>, requested: &Device) -> Result<Candidate> {
    let visible: Vec<_> = candidates.iter().map(|c| c.device.clone()).collect();
    ensure!(
        crate::unique(&visible).contains(requested),
        "USB identity or partition layout changed"
    );
    candidates
        .into_iter()
        .find(|c| &c.device == requested)
        .context("selected USB drive disappeared")
}

// Decode only fixed-width fields from DeviceIoControl replies. No unaligned
// references, unchecked variable-length arrays or bool transmutation.
fn field<const N: usize>(data: &[u8], offset: usize) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    bytes.copy_from_slice(
        data.get(offset..offset + N)
            .context("truncated Windows storage response")?,
    );
    Ok(bytes)
}

fn u32_at(data: &[u8], offset: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(field(data, offset)?))
}

fn u64_at(data: &[u8], offset: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(field(data, offset)?))
}

fn extents(data: &[u8]) -> Result<Vec<Extent>> {
    let count = u32_at(data, 0)? as usize;
    ensure!(
        count > 0 && count <= data.len().saturating_sub(8) / 24,
        "missing or truncated volume extents"
    );
    let mut result = Vec::with_capacity(count);
    for e in data[8..].as_chunks::<24>().0.iter().take(count) {
        let disk = u32_at(e, 0)?;
        let start = u64_at(e, 8)?;
        let length = u64_at(e, 16)?;
        ensure!(
            disk != u32::MAX
                && length > 0
                && start
                    .checked_add(length)
                    .is_some_and(|end| end <= i64::MAX as u64),
            "invalid volume extent"
        );
        result.push(Extent {
            disk,
            start,
            length,
        });
    }
    Ok(result)
}

fn storage_descriptor(data: &[u8], minimum: usize) -> Result<&[u8]> {
    let version = u32_at(data, 0)? as usize;
    let size = u32_at(data, 4)? as usize;
    ensure!(
        minimum <= version && version <= size,
        "invalid Windows storage descriptor version"
    );
    data.get(..size)
        .context("truncated Windows storage descriptor")
}

fn validate_handle(
    selected: &Candidate,
    number: &[u8],
    length: &[u8],
    alignment: &[u8],
    descriptor: &[u8],
) -> Result<()> {
    // STORAGE_DEVICE_NUMBER, GET_LENGTH_INFORMATION, STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR.
    ensure!(
        u32_at(number, 0)? == 7
            && u32_at(number, 4)? == selected.number
            && matches!(u32_at(number, 8)?, 0 | u32::MAX),
        "opened device is not the selected whole disk"
    );
    let alignment = storage_descriptor(alignment, 28)?;
    ensure!(
        u64_at(length, 0)? == selected.device.bytes
            && u32_at(alignment, 16)? == SECTOR
            && u32_at(alignment, 20)? == selected.physical_sector,
        "opened USB geometry changed"
    );
    // STORAGE_DEVICE_DESCRIPTOR contains byte offsets to variable-length ASCII strings.
    let descriptor = storage_descriptor(descriptor, 36)?;
    let offset = u32_at(descriptor, 24)? as usize;
    ensure!(
        u32_at(descriptor, 28)? == u32::from(USB) && offset >= 36,
        "missing USB hardware identity"
    );
    let serial = descriptor
        .get(offset..)
        .context("invalid hardware serial offset")?;
    let end = serial
        .iter()
        .position(|b| *b == 0)
        .context("unterminated USB serial")?;
    let serial = std::str::from_utf8(&serial[..end])?.trim();
    ensure!(
        serial.eq_ignore_ascii_case(&selected.device.serial),
        "opened USB serial changed"
    );
    Ok(())
}

fn with_volume_locks<L>(
    volumes: &[Volume],
    mut lock: impl FnMut(&Volume) -> Result<L>,
    verify: impl FnOnce(&[L]) -> Result<()>,
    mut dismount: impl FnMut(&L) -> Result<()>,
    write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    // On any failure Vec drops every handle, which releases the volume locks.
    // A busy volume must stop the operation before *any* explicit dismount.
    let held = volumes.iter().map(&mut lock).collect::<Result<Vec<_>>>()?;
    verify(&held)?;
    for handle in &held {
        dismount(handle)?;
    }
    write()
}

/// Read-only inventory channel for a host that denies standard users access
/// to the storage provider. Its entire request language is a bounded list of
/// *excluded* volume GUIDs. No file paths, write operations or disk locators.
pub(crate) mod probe {
    use super::*;
    use std::io::{Read, Write};

    const QUERY_LIMIT: usize = 16 * 1024;
    const REPLY_LIMIT: usize = 256 * 1024;

    fn check_roots(roots: &[String]) -> Result<()> {
        let mut seen = BTreeSet::new();
        ensure!(
            (1..=128).contains(&roots.len())
                && roots
                    .iter()
                    .all(|root| is_volume_root(root) && seen.insert(root.to_ascii_lowercase())),
            "expected unique protected Windows volumes"
        );
        Ok(())
    }

    fn send(output: &mut dyn Write, value: &impl Serialize, limit: usize) -> Result<()> {
        let frame = serde_json::to_vec(value)?;
        ensure!(frame.len() <= limit, "oversized Windows inventory message");
        output.write_all(&(frame.len() as u32).to_le_bytes())?;
        output.write_all(&frame)?;
        output.flush()?;
        Ok(())
    }

    fn receive<T: serde::de::DeserializeOwned>(
        input: &mut dyn Read,
        limit: usize,
    ) -> Result<Option<T>> {
        let mut header = [0; 4];
        if input.read(&mut header[..1])? == 0 {
            return Ok(None); // caller closed the session between complete requests
        }
        input.read_exact(&mut header[1..])?;
        let size = u32::from_le_bytes(header) as usize;
        ensure!(
            (1..=limit).contains(&size),
            "invalid Windows inventory message"
        );
        let mut frame = vec![0; size];
        input.read_exact(&mut frame)?;
        Ok(Some(serde_json::from_slice(&frame)?))
    }

    pub(crate) fn request(
        roots: &[String],
        output: &mut dyn Write,
        input: &mut dyn Read,
    ) -> Result<Vec<Device>> {
        check_roots(roots)?;
        send(output, &roots, QUERY_LIMIT)?;
        let devices: Vec<Device> = receive(input, REPLY_LIMIT)?
            .context("Windows inventory helper closed without responding")?;
        ensure!(
            crate::unique(&devices) == devices,
            "invalid Windows inventory response"
        );
        Ok(devices)
    }

    pub(crate) fn serve(
        input: &mut dyn Read,
        output: &mut dyn Write,
        mut inspect: impl FnMut(&[String]) -> Result<Vec<Device>>,
    ) -> Result<()> {
        while let Some(roots) = receive::<Vec<String>>(input, QUERY_LIMIT)? {
            check_roots(&roots)?;
            let devices = crate::unique(&inspect(&roots)?);
            send(output, &devices, REPLY_LIMIT)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        fs::{File, OpenOptions},
        io,
        mem::{offset_of, size_of},
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Parent, CR_SUCCESS, HDEVINFO,
                MAX_DEVICE_ID_LEN, SP_DEVICE_INTERFACE_DATA, SP_DEVINFO_DATA, SPINT_ACTIVE,
                SetupDiCreateDeviceInfoList, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
                SetupDiOpenDeviceInterfaceW,
            },
            Properties::{DEVPKEY_Device_LocationPaths, DEVPROP_TYPE_STRING_LIST},
        },
        Foundation::{ERROR_NO_MORE_FILES, ERROR_NO_MORE_ITEMS, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            FILE_DEVICE_DISK, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_WRITE_THROUGH,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FindFirstVolumeW,
            FindNextVolumeW, FindVolumeClose, GetDriveTypeW, GetFinalPathNameByHandleW,
            GetVolumePathNamesForVolumeNameW, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            SECURITY_ANONYMOUS, VOLUME_NAME_GUID,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{
                DISK_EXTENT, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_GET_LENGTH_INFO,
                IOCTL_DISK_IS_WRITABLE, IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_GET_DEVICE_NUMBER,
                IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR,
                STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER, STORAGE_PROPERTY_QUERY,
                StorageAccessAlignmentProperty, StorageDeviceProperty, VOLUME_DISK_EXTENTS,
            },
            WindowsProgramming::DRIVE_CDROM,
        },
    };
    use wmi::WMIConnection;

    // These are the Windows C ABI offsets used by the bounds-checked wire decoders.
    const _: () = {
        assert!(FILE_DEVICE_DISK == 7);
        assert!(offset_of!(STORAGE_DEVICE_NUMBER, PartitionNumber) == 8);
        assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, SerialNumberOffset) == 24);
        assert!(offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType) == 28);
        assert!(offset_of!(STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, BytesPerLogicalSector) == 16);
        assert!(offset_of!(STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, BytesPerPhysicalSector) == 20);
        assert!(offset_of!(VOLUME_DISK_EXTENTS, Extents) == 8);
        assert!(size_of::<DISK_EXTENT>() == 24);
        assert!(offset_of!(DISK_EXTENT, StartingOffset) == 8);
        assert!(offset_of!(DISK_EXTENT, ExtentLength) == 16);
    };

    // The paths for these commands are always generated from fresh native data.
    // The output cap makes oversized or inconsistent driver replies fail closed.
    fn ioctl(file: &File, code: u32, input: &[u8], capacity: u32) -> Result<Vec<u8>> {
        let mut bytes = vec![0u8; capacity as usize];
        let mut written = 0;
        // SAFETY: File owns a synchronous handle, and both buffers remain alive
        // and have exactly the declared lengths for the duration of this call.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                code,
                if input.is_empty() {
                    null()
                } else {
                    input.as_ptr().cast()
                },
                input.len().try_into()?,
                if capacity == 0 {
                    null_mut()
                } else {
                    bytes.as_mut_ptr().cast()
                },
                capacity,
                &mut written,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error())
                .with_context(|| format!("Windows device control {code:#x} failed"));
        }
        ensure!(written <= capacity, "oversized device control response");
        bytes.truncate(written as usize);
        Ok(bytes)
    }

    fn verify_disk(file: &File, selected: &Candidate) -> Result<()> {
        let property = |code: i32| {
            let mut query = [0; size_of::<STORAGE_PROPERTY_QUERY>()];
            query[..4].copy_from_slice(&code.to_le_bytes()); // PropertyStandardQuery = 0
            ioctl(file, IOCTL_STORAGE_QUERY_PROPERTY, &query, 65536)
        };
        validate_handle(
            selected,
            &ioctl(file, IOCTL_STORAGE_GET_DEVICE_NUMBER, &[], 12)?,
            &ioctl(file, IOCTL_DISK_GET_LENGTH_INFO, &[], 8)?,
            &property(StorageAccessAlignmentProperty)?,
            &property(StorageDeviceProperty)?,
        )?;
        ioctl(file, IOCTL_DISK_IS_WRITABLE, &[], 0).context("USB disk is not writable")?;
        Ok(())
    }

    struct Search(HANDLE);
    impl Drop for Search {
        fn drop(&mut self) {
            // SAFETY: this guard is created only for a valid volume-search handle.
            unsafe {
                FindVolumeClose(self.0);
            }
        }
    }

    fn roots() -> Result<Vec<String>> {
        let mut buffer = [0u16; 128];
        // SAFETY: buffer is writable for the supplied character count.
        let search = unsafe { FindFirstVolumeW(buffer.as_mut_ptr(), buffer.len() as u32) };
        if search == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error().into());
        }
        let search = Search(search);
        let mut names = Vec::new();
        loop {
            let end = buffer
                .iter()
                .position(|c| *c == 0)
                .context("invalid volume GUID")?;
            let root = String::from_utf16(&buffer[..end])?;
            ensure!(is_volume_root(&root), "unexpected Windows volume name");
            // SAFETY: the string above is NUL terminated. Ignore only optical
            // devices, which may have no medium and cannot be a disk extent.
            if unsafe { GetDriveTypeW(buffer.as_ptr()) } != DRIVE_CDROM {
                names.push(root);
            }
            // SAFETY: search is live and buffer can hold the stated number of wide characters.
            if unsafe { FindNextVolumeW(search.0, buffer.as_mut_ptr(), buffer.len() as u32) } == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
                    return Err(err.into());
                }
                return Ok(names);
            }
        }
    }

    fn mount_points(root: &str) -> Result<Vec<String>> {
        let name: Vec<_> = root.encode_utf16().chain([0]).collect();
        let mut output = vec![0u16; 32768];
        let mut size = 0;
        // SAFETY: name is NUL terminated, output and size are writable.
        if unsafe {
            GetVolumePathNamesForVolumeNameW(
                name.as_ptr(),
                output.as_mut_ptr(),
                output.len() as u32,
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        let mounts = output
            .get(..size as usize)
            .context("oversized mount list")?;
        mounts
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| Ok(String::from_utf16(s)?))
            .collect()
    }

    // Follow junctions and symlinks to the *actual* source volume. UNC sources
    // and device namespaces cannot prove a local backing disk.
    fn backing_root(path: &Path) -> Result<String> {
        ensure!(
            matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
                && path.is_absolute(),
            "cannot prove a local source path"
        );
        let file = OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .security_qos_flags(SECURITY_ANONYMOUS)
            .open(path)?;
        let mut buffer = vec![0u16; 32768];
        // SAFETY: file owns the live handle and buffer holds the stated number of UTF-16 units.
        let n = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                VOLUME_NAME_GUID,
            )
        };
        if n == 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!((n as usize) < buffer.len(), "source path too long");
        let path = String::from_utf16(&buffer[..n as usize])?;
        let root = path
            .get(..49)
            .context("source has no Windows volume GUID")?;
        ensure!(is_volume_root(root), "unresolved backing disk");
        Ok(root.to_owned())
    }

    fn open_volume(root: &str, writable: bool) -> Result<File> {
        ensure!(is_volume_root(root), "invalid volume name");
        let mut options = OpenOptions::new();
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        if writable {
            options.read(true).write(true);
        } else {
            options.access_mode(0);
        }
        // A trailing backslash would open the root directory instead of the volume.
        Ok(options.open(root.trim_end_matches('\\'))?)
    }

    fn volume_extents(file: &File) -> Result<Vec<Extent>> {
        extents(&ioctl(
            file,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            &[],
            65536,
        )?)
    }

    struct Locked {
        root: String,
        file: File,
    }

    fn lock(volume: &Volume) -> Result<Locked> {
        let file = open_volume(&volume.root, true)?;
        ensure!(
            volume_extents(&file)? == volume.extents,
            "volume moved to a different device"
        );
        ioctl(&file, FSCTL_LOCK_VOLUME, &[], 0)
            .context("USB volume is in use, close its applications and retry")?;
        Ok(Locked {
            root: volume.root.clone(),
            file,
        })
    }

    #[derive(Deserialize)]
    struct PageFile {
        #[serde(rename = "Name")]
        name: PathBuf,
    }

    fn protected_roots(exclude: &[PathBuf]) -> Result<Vec<String>> {
        let roots: BTreeSet<_> = exclude
            .iter()
            .map(|path| backing_root(path))
            .collect::<Result<_>>()?;
        Ok(roots.into_iter().collect())
    }

    struct DeviceList(HDEVINFO);
    impl Drop for DeviceList {
        fn drop(&mut self) {
            // SAFETY: this guard owns a successful SetupDiCreateDeviceInfoList.
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }

    // Some USB bridges omit MSFT_Disk.Location. Resolve the exact interface
    // from MSFT_Disk.Path in a private, initially empty SetupAPI information
    // set. No files are opened and no computer configuration is changed.
    fn pnp_location(path: &str) -> Option<String> {
        if !interface_path(path) {
            return None;
        }
        let name: Vec<_> = path.encode_utf16().chain([0]).collect();
        // SAFETY: both optional parameters are absent, selecting the local computer.
        let list = unsafe { SetupDiCreateDeviceInfoList(null(), null_mut()) };
        if list == INVALID_HANDLE_VALUE as isize {
            return None;
        }
        let list = DeviceList(list);
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: name is NUL terminated, list is live, both output structures
        // have their ABI sizes and remain valid throughout the calls.
        if unsafe { SetupDiOpenDeviceInterfaceW(list.0, name.as_ptr(), 0, &mut interface) } == 0
            || interface.Flags & SPINT_ACTIVE == 0
            || unsafe { SetupDiEnumDeviceInfo(list.0, 0, &mut device) } == 0
        {
            return None;
        }
        let mut node = device.DevInst;
        // SAFETY: no second device should have been added to this private set.
        if unsafe { SetupDiEnumDeviceInfo(list.0, 1, &mut device) } != 0
            || io::Error::last_os_error().raw_os_error() != Some(ERROR_NO_MORE_ITEMS as i32)
        {
            return None;
        }
        // Walk only as far as the nearest USB device. Taking an upstream hub's
        // location after an unsuccessful device lookup would conflate its ports.
        for _ in 0..8 {
            let mut id = [0; MAX_DEVICE_ID_LEN as usize];
            // SAFETY: id has the exact supplied capacity in wide characters.
            if unsafe { CM_Get_Device_IDW(node, id.as_mut_ptr(), MAX_DEVICE_ID_LEN, 0) }
                != CR_SUCCESS
            {
                return None;
            }
            let len = id.iter().position(|v| *v == 0)?;
            let instance = String::from_utf16(&id[..len]).ok()?.to_ascii_uppercase();
            if instance.starts_with(r"USB\VID_") {
                let mut words = vec![0u16; 32768];
                let mut size = (words.len() * 2) as u32;
                let mut kind = 0;
                // SAFETY: property buffer has the stated byte size; kind and
                // size are writable. Validate all returned lengths before use.
                let status = unsafe {
                    CM_Get_DevNode_PropertyW(
                        node,
                        &DEVPKEY_Device_LocationPaths,
                        &mut kind,
                        words.as_mut_ptr().cast(),
                        &mut size,
                        0,
                    )
                };
                if status != CR_SUCCESS
                    || kind != DEVPROP_TYPE_STRING_LIST
                    || !size.is_multiple_of(2)
                {
                    return None;
                }
                return usb_location(words.get(..(size / 2) as usize)?);
            }
            let mut parent = 0;
            // SAFETY: parent is a writable DEVINST and the call only queries topology.
            if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
                return None;
            }
            node = parent;
        }
        None
    }

    fn inventory(protected: &[String], locks: &[Locked]) -> Result<Vec<Candidate>> {
        // WMI is accessed directly. An elevated helper never starts a shell,
        // looks up commands on PATH or loads a user PowerShell profile.
        let wmi = WMIConnection::with_namespace_path(r"ROOT\Microsoft\Windows\Storage")?;
        let mut disks: Vec<Disk> = wmi.raw_query("SELECT * FROM MSFT_Disk WHERE BusType = 7")?;
        let mut partitions = Vec::new();
        for disk in &mut disks {
            if identifier(&disk.location).is_empty() {
                disk.location = pnp_location(&disk.path);
            }
            let query = format!(
                "SELECT * FROM MSFT_Partition WHERE DiskNumber = {}",
                disk.number
            );
            partitions.extend(wmi.raw_query::<Partition>(query)?);
        }
        let mut excluded_roots = vec![backing_root(&crate::windows_ipc::windows_directory()?)?];
        excluded_roots.extend_from_slice(protected);
        for page in
            WMIConnection::new()?.raw_query::<PageFile>("SELECT Name FROM Win32_PageFileUsage")?
        {
            // The page file itself is locked. Its directory resolves the mount.
            excluded_roots.push(backing_root(
                page.name.parent().context("missing page file directory")?,
            )?);
        }
        let mut volumes = Vec::new();
        for root in roots()? {
            let mounts = mount_points(&root)?;
            // FSCTL_LOCK_VOLUME forbids a second open, so reuse the exact handle.
            let extents = match locks.iter().find(|v| v.root == root) {
                Some(held) => volume_extents(&held.file)?,
                None => volume_extents(&open_volume(&root, false)?)?,
            };
            volumes.push(Volume {
                root,
                mounts,
                extents,
            });
        }
        Inventory {
            disks,
            partitions,
            volumes,
            excluded_roots,
        }
        .candidates()
    }

    pub(crate) fn inspect_roots(roots: &[String]) -> Result<Vec<Device>> {
        Ok(inventory(roots, &[])?
            .into_iter()
            .map(|d| d.device)
            .collect())
    }

    fn access_denied(error: &anyhow::Error) -> bool {
        match error.downcast_ref::<wmi::WMIError>() {
            // E_ACCESSDENIED or WBEM_E_ACCESS_DENIED. Unknown errors, missing
            // fields and ambiguous hardware must never cause a UAC request.
            Some(wmi::WMIError::HResultError { hres }) => {
                matches!(*hres as u32, 0x80070005 | 0x80041003)
            }
            _ => error
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied),
        }
    }

    pub(crate) fn discover(exclude: &[PathBuf]) -> Result<Vec<Device>> {
        // Resolve paths in the caller's own security context even on restricted
        // hosts. The inspector can only subtract GUIDs from its native results.
        let roots = protected_roots(exclude)?;
        match inspect_roots(&roots) {
            Err(error) if access_denied(&error) => crate::windows_ipc::inspect(&roots),
            other => other,
        }
    }

    pub(crate) fn operate(
        device: &Device,
        exclude: &[PathBuf],
        write: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        let selected = select(inventory(&protected_roots(exclude)?, &[])?, device)?;
        // Never open the supplied id. Allow read-only inspection, deny another raw
        // writer, and keep the same handle through write, flush, read-back and eject.
        let mut disk = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_WRITE_THROUGH)
            .open(format!(r"\\.\PhysicalDrive{}", selected.number))
            .context("cannot claim physical USB drive")?;
        verify_disk(&disk, &selected)?;
        with_volume_locks(
            &selected.volumes,
            lock,
            |held| {
                select(inventory(&protected_roots(exclude)?, held)?, device)
                    .context("USB topology changed during lock acquisition")?;
                Ok(())
            },
            |volume| {
                ioctl(&volume.file, FSCTL_DISMOUNT_VOLUME, &[], 0)
                    .context("Windows refused to dismount a locked volume")?;
                Ok(())
            },
            || {
                // Reject removal or a media change even if the device number was reused.
                verify_disk(&disk, &selected)?;
                write(&mut disk)?;
                disk.sync_all()?;
                // Some USB bridges do not implement logical eject. Never report a
                // successful ejection on those devices, even after a verified write.
                ioctl(&disk, IOCTL_STORAGE_EJECT_MEDIA, &[], 0).context(
                    "USB verified, but Windows could not eject it. Use Safely Remove Hardware",
                )?;
                Ok(())
            },
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn permit_inspection_fallback_only_for_explicit_access_denials() {
            let hresult =
                |code: u32| anyhow::Error::from(wmi::WMIError::HResultError { hres: code as i32 });
            assert!(access_denied(&hresult(0x8007_0005)));
            assert!(access_denied(&hresult(0x8004_1003)));
            assert!(access_denied(
                &anyhow::Error::from(io::Error::from(io::ErrorKind::PermissionDenied))
                    .context("Win32 volume enumeration")
            ));
            assert!(!access_denied(&hresult(0x8004_1002))); // WBEM_E_NOT_FOUND
            assert!(!access_denied(&anyhow::Error::from(io::Error::from(
                io::ErrorKind::InvalidData
            ))));
            assert!(!access_denied(&anyhow::anyhow!("ambiguous USB layout")));
        }

        #[test]
        fn rejects_nonlocal_sources_before_creating_handles() {
            for path in [
                r"relative.exe",
                r"\\server\share\installer",
                r"\\.\PhysicalDrive0",
            ] {
                assert!(backing_root(Path::new(path)).is_err());
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/fixtures/windows/policy.rs"]
mod tests;
