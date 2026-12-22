//! Windows-only adapter tests. Only ordinary temporary File handles are opened.
#![allow(
    non_snake_case,
    reason = "The test doubles use Win32 names and signatures"
)]

use super::*;

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    io::{Read, Seek, Write},
};
use windows_sys::{
    Win32::{
        Foundation::{DEVPROPKEY, ERROR_INVALID_DATA, HWND, SetLastError},
        System::IO::OVERLAPPED,
    },
    core::GUID,
};

const INVENTORY: &str = include_str!("../../../tests/fixtures/windows/inventory.json");
const OPTICAL: &str = r"\\?\Volume{12345678-9abc-4def-8abc-000000000004}\";
const STORAGE: &str = r"ROOT\Microsoft\Windows\Storage";
const SEARCH: HANDLE = std::ptr::without_provenance_mut(42);
const LIST: HDEVINFO = 80;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Fault {
    None,
    Denied,
    InvalidQuery,
    MissingLocation,
    PagefileOnTarget,
    UnknownPagefile,
    First,
    Next,
    Mounts,
    Backing,
    BadCount,
    Control(u32),
    UnsupportedEject,
    BusySecondVolume,
    VolumeMoved,
    DifferentDisk,
    NewSerial,
    CreateList,
    OpenInterface,
    DuplicateDevice,
    DeviceId,
    BadProperty,
    MissingParent,
    DeepTree,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Source(usize),
    Volume(usize),
    Disk,
}

struct Host {
    inventory: Inventory,
    fault: Fault,
    handles: HashMap<usize, Target>,
    roots_seen: usize,
    searches_closed: usize,
    lists_closed: usize,
    opened: Vec<Target>,
    inspections: Vec<Vec<String>>,
    locked: Vec<usize>,
    dismounted: Vec<usize>,
    verified: usize,
    writes: usize,
    ejected: bool,
}

impl Host {
    fn new(fault: Fault) -> Self {
        Self {
            inventory: serde_json::from_str(INVENTORY).unwrap(),
            fault,
            handles: HashMap::new(),
            roots_seen: 0,
            searches_closed: 0,
            lists_closed: 0,
            opened: vec![],
            inspections: vec![],
            locked: vec![],
            dismounted: vec![],
            verified: 0,
            writes: 0,
            ejected: false,
        }
    }

    fn volume(&self, root: &str) -> usize {
        self.inventory
            .volumes
            .iter()
            .position(|v| v.root == root)
            .unwrap()
    }
}

thread_local! {
    static HOST: RefCell<Host> = RefCell::new(Host::new(Fault::None));
}

fn fault() -> Fault {
    HOST.with_borrow(|h| h.fault)
}

fn reset(fault: Fault) {
    HOST.with_borrow_mut(|h| *h = Host::new(fault));
}

// Only this process-local spy can be called for elevation during these tests.
pub(super) fn inspect(roots: &[String]) -> Result<Vec<Device>> {
    HOST.with_borrow_mut(|h| h.inspections.push(roots.to_vec()));
    Ok(vec![expected()])
}

fn expected() -> Device {
    serde_json::from_str::<Inventory>(INVENTORY)
        .unwrap()
        .candidates()
        .unwrap()
        .remove(0)
        .device
}

pub(super) struct WMIConnection {
    storage: bool,
}

impl WMIConnection {
    pub(super) fn new() -> Result<Self> {
        Ok(Self { storage: false })
    }

    pub(super) fn with_namespace_path(path: &str) -> Result<Self> {
        assert_eq!(path, STORAGE);
        if matches!(fault(), Fault::Denied | Fault::InvalidQuery) {
            let code = if fault() == Fault::Denied {
                0x8004_1003_u32
            } else {
                0x8004_1002
            };
            return Err(wmi::WMIError::HResultError { hres: code as i32 }.into());
        }
        Ok(Self { storage: true })
    }

    pub(super) fn raw_query<Row: serde::de::DeserializeOwned>(
        &self,
        query: impl AsRef<str>,
    ) -> Result<Vec<Row>> {
        Ok(serde_json::from_value(self.rows(query.as_ref()))?)
    }

    fn rows(&self, query: &str) -> serde_json::Value {
        HOST.with_borrow(|h| match (self.storage, query) {
            (true, "SELECT * FROM MSFT_Disk WHERE BusType = 7") => {
                let mut disks = h.inventory.disks.clone();
                if h.fault == Fault::MissingLocation {
                    disks[0].location = None;
                }
                if h.fault == Fault::DifferentDisk && !h.locked.is_empty() {
                    disks[0].unique_id = Some("replacement".into());
                }
                serde_json::json!(disks)
            }
            (true, query) => {
                assert_eq!(query, "SELECT * FROM MSFT_Partition WHERE DiskNumber = 2");
                serde_json::json!(h.inventory.partitions)
            }
            (false, query) => {
                assert_eq!(query, "SELECT Name FROM Win32_PageFileUsage");
                let path = match h.fault {
                    Fault::PagefileOnTarget => r"E:\pagefile.sys",
                    Fault::UnknownPagefile => r"\\other\share\pagefile.sys",
                    _ => r"C:\pagefile.sys",
                };
                serde_json::json!([{"Name": path}])
            }
        })
    }
}

// Resolve only known fixture targets. No supplied path is ever passed to the OS.
#[derive(Default)]
pub(super) struct OpenOptions {
    read: bool,
    write: bool,
    share: u32,
    flags: u32,
    qos: Option<u32>,
    access: Option<u32>,
}

impl OpenOptions {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn read(&mut self, enable: bool) -> &mut Self {
        self.read = enable;
        self
    }

    pub(super) fn write(&mut self, enable: bool) -> &mut Self {
        self.write = enable;
        self
    }

    pub(super) fn share_mode(&mut self, mode: u32) -> &mut Self {
        self.share = mode;
        self
    }

    pub(super) fn access_mode(&mut self, mode: u32) -> &mut Self {
        self.access = Some(mode);
        self
    }

    pub(super) fn custom_flags(&mut self, mode: u32) -> &mut Self {
        self.flags = mode;
        self
    }

    pub(super) fn security_qos_flags(&mut self, mode: u32) -> &mut Self {
        self.qos = Some(mode);
        self
    }

    pub(super) fn open(&self, path: impl AsRef<Path>) -> io::Result<File> {
        self.open_fixture(path.as_ref().to_str().unwrap())
    }

    fn open_fixture(&self, path: &str) -> io::Result<File> {
        let file = tempfile::tempfile()?;
        HOST.with_borrow_mut(|h| {
            let target = if path == r"\\.\PhysicalDrive2" {
                assert!(self.read && self.write);
                assert_eq!(self.share, FILE_SHARE_READ);
                assert_eq!(self.flags, FILE_FLAG_WRITE_THROUGH);
                Target::Disk
            } else if path.starts_with(r"\\?\Volume{") {
                assert!(!path.ends_with('\\'));
                let id = h.volume(&format!("{path}\\"));
                assert!(!h.locked.contains(&id), "reopened a locked volume");
                assert_eq!(self.share, FILE_SHARE_READ | FILE_SHARE_WRITE);
                if self.write {
                    assert!(id != 0 && self.read);
                } else {
                    assert_eq!(self.access, Some(0));
                }
                Target::Volume(id)
            } else {
                assert_eq!(self.access, Some(0));
                assert_eq!(self.qos, Some(SECURITY_ANONYMOUS));
                assert_eq!(self.flags, FILE_FLAG_BACKUP_SEMANTICS);
                assert_eq!(
                    self.share,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
                );
                Target::Source(usize::from(matches!(path, r"E:\" | r"C:\link-to-usb")))
            };
            h.opened.push(target);
            h.handles.insert(file.as_raw_handle() as usize, target);
        });
        Ok(file)
    }
}

// SAFETY for the bindings below: the native adapter passes synchronous, live
// buffers with the indicated sizes. Every simulated write checks capacity.
unsafe fn put(text: &str, dest: *mut u16, capacity: u32) -> u32 {
    let words: Vec<_> = text.encode_utf16().chain([0]).collect();
    assert!(words.len() <= capacity as usize);
    unsafe { dest.copy_from_nonoverlapping(words.as_ptr(), words.len()) };
    words.len() as u32
}

unsafe fn wide(src: *const u16) -> String {
    // All input names are NUL-terminated strings owned by the caller.
    let mut len = 0;
    unsafe {
        while *src.add(len) != 0 {
            len += 1;
        }
        String::from_utf16(std::slice::from_raw_parts(src, len)).unwrap()
    }
}

pub(super) unsafe fn FindFirstVolumeW(dest: *mut u16, capacity: u32) -> HANDLE {
    if fault() == Fault::First {
        return INVALID_HANDLE_VALUE;
    }
    HOST.with_borrow_mut(|h| {
        h.roots_seen = 1;
        unsafe { put(&h.inventory.volumes[0].root, dest, capacity) };
    });
    SEARCH
}

pub(super) unsafe fn FindNextVolumeW(search: HANDLE, dest: *mut u16, capacity: u32) -> i32 {
    assert_eq!(search, SEARCH);
    if fault() == Fault::Next {
        unsafe { SetLastError(ERROR_INVALID_DATA) };
        return 0;
    }
    let more = HOST.with_borrow_mut(|h| {
        let root = match h.roots_seen {
            1 | 2 => &h.inventory.volumes[h.roots_seen].root,
            3 => OPTICAL,
            _ => return false,
        };
        unsafe { put(root, dest, capacity) };
        h.roots_seen += 1;
        true
    });
    if !more {
        unsafe { SetLastError(ERROR_NO_MORE_FILES) };
    }
    more.into()
}

pub(super) unsafe fn FindVolumeClose(search: HANDLE) -> i32 {
    assert_eq!(search, SEARCH);
    HOST.with_borrow_mut(|h| h.searches_closed += 1);
    1
}

pub(super) unsafe fn GetDriveTypeW(name: *const u16) -> u32 {
    if unsafe { wide(name) } == OPTICAL {
        DRIVE_CDROM
    } else {
        2
    }
}

pub(super) unsafe fn GetVolumePathNamesForVolumeNameW(
    name: *const u16,
    dest: *mut u16,
    capacity: u32,
    length: *mut u32,
) -> i32 {
    if fault() == Fault::Mounts {
        return 0;
    }
    let root = unsafe { wide(name) };
    let mounts = HOST.with_borrow(|h| h.inventory.volumes[h.volume(&root)].mounts.join("\0"));
    unsafe { *length = put(&format!("{mounts}\0"), dest, capacity) };
    1
}

pub(super) unsafe fn GetFinalPathNameByHandleW(
    file: HANDLE,
    dest: *mut u16,
    capacity: u32,
    flags: u32,
) -> u32 {
    assert_eq!(flags, VOLUME_NAME_GUID);
    HOST.with_borrow(|h| {
        let live = h
            .handles
            .get(&(file as usize))
            .filter(|_| h.fault != Fault::Backing);
        let Some(Target::Source(id)) = live else {
            return 0;
        };
        let path = format!("{}setup", h.inventory.volumes[*id].root);
        unsafe { put(&path, dest, capacity) - 1 }
    })
}

pub(super) unsafe fn SetupDiCreateDeviceInfoList(guid: *const GUID, parent: HWND) -> HDEVINFO {
    assert!(guid.is_null() && parent.is_null());
    if fault() == Fault::CreateList {
        INVALID_HANDLE_VALUE as isize
    } else {
        LIST
    }
}

pub(super) unsafe fn SetupDiDestroyDeviceInfoList(list: HDEVINFO) -> i32 {
    assert_eq!(list, LIST);
    HOST.with_borrow_mut(|h| h.lists_closed += 1);
    1
}

pub(super) unsafe fn SetupDiOpenDeviceInterfaceW(
    list: HDEVINFO,
    path: *const u16,
    flags: u32,
    interface: *mut SP_DEVICE_INTERFACE_DATA,
) -> i32 {
    assert_eq!((list, flags), (LIST, 0));
    HOST.with_borrow(|h| assert_eq!(unsafe { wide(path) }, h.inventory.disks[0].path));
    let interface = unsafe { &mut *interface };
    assert_eq!(
        interface.cbSize as usize,
        size_of::<SP_DEVICE_INTERFACE_DATA>()
    );
    if fault() == Fault::OpenInterface {
        return 0;
    }
    interface.Flags = SPINT_ACTIVE;
    1
}

pub(super) unsafe fn SetupDiEnumDeviceInfo(
    list: HDEVINFO,
    index: u32,
    device: *mut SP_DEVINFO_DATA,
) -> i32 {
    assert_eq!(list, LIST);
    let device = unsafe { &mut *device };
    assert_eq!(device.cbSize as usize, size_of::<SP_DEVINFO_DATA>());
    if index == 1 && fault() != Fault::DuplicateDevice {
        unsafe { SetLastError(ERROR_NO_MORE_ITEMS) };
        return 0;
    }
    device.DevInst = 10 + index;
    1
}

pub(super) unsafe fn CM_Get_Device_IDW(
    node: u32,
    dest: *mut u16,
    capacity: u32,
    flags: u32,
) -> u32 {
    assert_eq!(flags, 0);
    if fault() == Fault::DeviceId {
        return 1;
    }
    let id = if node == 11 && fault() != Fault::DeepTree {
        r"usb\vid_0321&pid_2000\LABX1234"
    } else {
        r"SCSI\Disk\0"
    };
    unsafe { put(id, dest, capacity) };
    CR_SUCCESS
}

pub(super) unsafe fn CM_Get_Parent(parent: *mut u32, node: u32, flags: u32) -> u32 {
    assert_eq!(flags, 0);
    if fault() == Fault::MissingParent {
        return 1;
    }
    assert!(node < 18);
    unsafe { *parent = node + 1 };
    CR_SUCCESS
}

pub(super) unsafe fn CM_Get_DevNode_PropertyW(
    node: u32,
    key: *const DEVPROPKEY,
    kind: *mut u32,
    dest: *mut u8,
    size: *mut u32,
    flags: u32,
) -> u32 {
    assert_eq!((node, flags), (11, 0));
    assert_eq!(unsafe { (*key).pid }, DEVPKEY_Device_LocationPaths.pid);
    let route = HOST.with_borrow(|h| h.inventory.disks[0].location.clone().unwrap());
    unsafe {
        *kind = DEVPROP_TYPE_STRING_LIST;
        *size = put(&format!("ACPI(USB)\0{route}\0"), dest.cast(), *size / 2) * 2;
        if fault() == Fault::BadProperty {
            *size -= 1;
        }
    }
    CR_SUCCESS
}

// Encode independent, ABI-shaped driver responses. Only the production code
// decodes these buffers and decides whether it can continue.
fn reply(host: &mut Host, target: Target, code: u32, property: Option<i32>) -> Option<Vec<u8>> {
    let disk = &host.inventory.disks[0];
    Some(match (target, code) {
        (Target::Volume(id), IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS) => {
            let extent = &host.inventory.volumes[id].extents[0];
            let mut data = vec![0; 32];
            data[0] = 1;
            data[8..12].copy_from_slice(&extent.disk.to_le_bytes());
            data[16..24].copy_from_slice(&extent.start.to_le_bytes());
            data[24..32].copy_from_slice(&extent.length.to_le_bytes());
            if host.fault == Fault::VolumeMoved && id == 1 && host.verified > 0 {
                data[8] = 4;
            }
            data
        }
        (Target::Disk, IOCTL_STORAGE_GET_DEVICE_NUMBER) => {
            let mut data = vec![0; 12];
            data[0] = FILE_DEVICE_DISK as u8;
            data[4..8].copy_from_slice(&disk.number.to_le_bytes());
            data
        }
        (Target::Disk, IOCTL_DISK_GET_LENGTH_INFO) => disk.size.to_le_bytes().to_vec(),
        (Target::Disk, IOCTL_STORAGE_QUERY_PROPERTY) => {
            if property == Some(StorageAccessAlignmentProperty) {
                let mut data = vec![0; 28];
                data[0] = 28;
                data[4] = 28;
                data[16..20].copy_from_slice(&disk.logical_sector_size.to_le_bytes());
                data[20..24].copy_from_slice(&disk.physical_sector_size.to_le_bytes());
                return Some(data);
            }
            assert_eq!(property, Some(StorageDeviceProperty));
            let mut data = vec![0; 64];
            data[0] = 40;
            data[4] = 64;
            data[24] = 40;
            data[28] = disk.bus_type as u8;
            let serial = if host.fault == Fault::NewSerial && host.verified == 1 {
                "other1234"
            } else {
                identifier(&disk.serial_number)
            };
            data[40..40 + serial.len()].copy_from_slice(serial.as_bytes());
            data
        }
        (Target::Disk, IOCTL_DISK_IS_WRITABLE) => {
            host.verified += 1;
            vec![]
        }
        (Target::Volume(id), FSCTL_LOCK_VOLUME) => {
            assert_eq!(host.verified, 1);
            assert!(host.dismounted.is_empty());
            host.locked.push(id);
            vec![]
        }
        (Target::Volume(id), FSCTL_DISMOUNT_VOLUME) => {
            assert_eq!(host.locked, [1, 2]);
            assert_eq!(host.searches_closed, 2);
            host.dismounted.push(id);
            vec![]
        }
        (Target::Disk, IOCTL_STORAGE_EJECT_MEDIA) if host.fault != Fault::UnsupportedEject => {
            assert_eq!(host.writes, 1);
            host.ejected = true;
            vec![]
        }
        _ => return None,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "Matches the Win32 DeviceIoControl ABI"
)]
pub(super) unsafe fn DeviceIoControl(
    handle: HANDLE,
    code: u32,
    input: *const c_void,
    input_len: u32,
    output: *mut c_void,
    capacity: u32,
    written: *mut u32,
    overlapped: *mut OVERLAPPED,
) -> i32 {
    assert!(overlapped.is_null());
    assert_eq!(output.is_null(), capacity == 0);
    let property = if code == IOCTL_STORAGE_QUERY_PROPERTY {
        assert_eq!(input_len as usize, size_of::<STORAGE_PROPERTY_QUERY>());
        let bytes = unsafe { std::slice::from_raw_parts(input.cast::<u8>(), input_len as usize) };
        assert!(bytes[4..].iter().all(|b| *b == 0));
        Some(i32::from_le_bytes(bytes[..4].try_into().unwrap()))
    } else {
        assert!(input.is_null() && input_len == 0);
        None
    };
    HOST.with_borrow_mut(|h| {
        let target = h.handles[&(handle as usize)];
        if h.fault == Fault::Control(code)
            || (h.fault == Fault::BusySecondVolume
                && code == FSCTL_LOCK_VOLUME
                && target == Target::Volume(2))
        {
            return 0;
        }
        let Some(bytes) = reply(h, target, code, property) else {
            return 0;
        };
        assert!(bytes.len() <= capacity as usize);
        unsafe {
            if !bytes.is_empty() {
                output
                    .cast::<u8>()
                    .copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            }
            *written = if h.fault == Fault::BadCount {
                capacity + 1
            } else {
                bytes.len() as u32
            };
        }
        1
    })
}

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
    reset(Fault::None);
    for path in [
        r"relative.exe",
        r"\\server\share\installer",
        r"\\.\PhysicalDrive0",
    ] {
        assert!(discover(&[PathBuf::from(path)]).is_err());
    }
    HOST.with_borrow(|h| assert!(h.opened.is_empty() && h.inspections.is_empty()));
}

#[test]
fn discovery_checks_protected_roots_source_aliases_and_permission_fallback() {
    reset(Fault::None);
    let sources = [PathBuf::from(r"C:\setup"), PathBuf::from(r"C:\cache")];
    let boot = HOST.with_borrow(|h| h.inventory.excluded_roots.clone());
    assert_eq!(protected_roots(&sources).unwrap(), boot);
    assert_eq!(crate::discover().unwrap(), [expected()]);
    assert_eq!(discover(&sources).unwrap(), [expected()]);
    let alias = [PathBuf::from(r"C:\link-to-usb")];
    assert!(discover(&alias).unwrap().is_empty());
    assert!((crate::SYSTEM.acquire)(&expected(), &alias, &mut write_and_verify).is_err());
    HOST.with_borrow(|h| assert!(!h.opened.contains(&Target::Disk)));
    assert!(open_volume(r"\\.\PhysicalDrive2", true).is_err());
    reset(Fault::PagefileOnTarget);
    assert!(discover(&sources).unwrap().is_empty());
    reset(Fault::MissingLocation);
    assert_eq!(discover(&sources).unwrap(), [expected()]);
    HOST.with_borrow(|h| assert_eq!(h.lists_closed, 1));
    reset(Fault::InvalidQuery);
    assert!(discover(&sources).is_err());
    HOST.with_borrow(|h| assert!(h.inspections.is_empty()));
    reset(Fault::Denied);
    assert_eq!(discover(&sources).unwrap(), [expected()]);
    HOST.with_borrow(|h| assert_eq!(h.inspections, [boot]));
}

#[test]
fn incomplete_volume_inventory_releases_search_and_never_opens_a_disk() {
    for case in [
        Fault::First,
        Fault::Next,
        Fault::Mounts,
        Fault::Backing,
        Fault::UnknownPagefile,
        Fault::BadCount,
    ] {
        reset(case);
        assert!(inspect_roots(&[]).is_err(), "{case:?}");
        HOST.with_borrow(|h| {
            assert_eq!(
                h.searches_closed,
                usize::from(!matches!(
                    case,
                    Fault::First | Fault::Backing | Fault::UnknownPagefile
                ))
            );
            assert!(!h.opened.contains(&Target::Disk));
        });
    }
}

#[test]
fn pnp_requires_one_active_interface_and_a_unique_nearby_usb_parent() {
    reset(Fault::None);
    let disk = HOST.with_borrow(|h| h.inventory.disks[0].clone());
    assert!(pnp_location("not an interface").is_none());
    assert_eq!(pnp_location(&disk.path), disk.location);
    for case in [
        Fault::CreateList,
        Fault::OpenInterface,
        Fault::DuplicateDevice,
        Fault::DeviceId,
        Fault::BadProperty,
        Fault::MissingParent,
        Fault::DeepTree,
    ] {
        reset(case);
        assert_eq!(pnp_location(&disk.path), None, "{case:?}");
        HOST.with_borrow(|h| assert_eq!(h.lists_closed, usize::from(case != Fault::CreateList)));
    }
}

fn write_and_verify(file: &mut File) -> Result<()> {
    HOST.with_borrow_mut(|h| {
        assert_eq!(h.verified, 2);
        assert_eq!(h.dismounted, [1, 2]);
        assert!(!h.ejected);
        assert_eq!(h.handles[&(file.as_raw_handle() as usize)], Target::Disk);
        h.writes += 1;
    });
    let mut block = [0x73; 512];
    file.write_all(&block)?;
    file.sync_all()?;
    file.rewind()?;
    block.fill(0);
    file.read_exact(&mut block)?;
    assert_eq!(block, [0x73; 512]);
    Ok(())
}

#[test]
fn only_a_verified_write_to_the_same_handle_can_eject() {
    reset(Fault::None);
    let device = expected();
    (crate::SYSTEM.acquire)(&device, &[], &mut write_and_verify).unwrap();
    HOST.with_borrow(|h| {
        assert!(h.ejected);
        assert_eq!(h.opened.iter().filter(|t| **t == Target::Disk).count(), 1);
    });
    reset(Fault::None);
    let mut cancel = |_: &mut File| anyhow::bail!("cancelled");
    assert!((crate::SYSTEM.acquire)(&device, &[], &mut cancel).is_err());
    HOST.with_borrow(|h| assert!(!h.ejected));
    reset(Fault::UnsupportedEject);
    let err = (crate::SYSTEM.acquire)(&device, &[], &mut write_and_verify).unwrap_err();
    assert!(err.to_string().contains("Safely Remove Hardware"));
    HOST.with_borrow(|h| assert_eq!(h.writes, 1));
}

#[test]
fn unsafe_handles_and_mid_lock_changes_stop_before_the_first_write() {
    let mut cases = vec![
        Fault::BusySecondVolume,
        Fault::VolumeMoved,
        Fault::DifferentDisk,
        Fault::NewSerial,
    ];
    cases.extend(
        [
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            IOCTL_DISK_GET_LENGTH_INFO,
            IOCTL_STORAGE_QUERY_PROPERTY,
            IOCTL_DISK_IS_WRITABLE,
            FSCTL_DISMOUNT_VOLUME,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        ]
        .map(Fault::Control),
    );
    for case in cases {
        reset(case);
        assert!(
            (crate::SYSTEM.acquire)(&expected(), &[], &mut write_and_verify).is_err(),
            "{case:?}"
        );
        HOST.with_borrow(|h| {
            assert!(!h.ejected);
            assert_eq!(h.writes, 0, "{case:?}");
            match case {
                Fault::NewSerial => assert_eq!(h.dismounted, [1, 2]),
                _ => assert!(h.dismounted.is_empty()),
            }
            if case == Fault::BusySecondVolume {
                assert_eq!(h.locked, [1]);
            }
        });
    }
}
