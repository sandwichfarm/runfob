//! Exercise the real named pipe, process handles, COM lifecycle and descriptor
//! parsing. The only process a test may start is an unelevated copy of this
//! test binary. Never invoke ShellExecuteExW or change an actual directory ACL.
use super::*;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::os::windows::io::IntoRawHandle;
use std::process::{Command, Stdio};
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, HANDLE, SetLastError},
    Security,
    System::{SystemInformation, Threading},
};

const PEER_ARGS: &str = "RUNFOB_TEST_PIPE_RENDEZVOUS";
const ROOT: &str = r"\\?\Volume{12345678-9abc-4def-8abc-000000000001}\";

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Standard,
    Peer,
    Stage,
    Reparse,
    BadRole,
    MissingPid,
    BadPid,
    NoThread,
    ShortElevation,
    DenyAcl,
    NoWindowsDirectory,
    NoProcess,
    WrongImage,
    ServerExited,
    ChildExited,
    ConnectTimeout,
    ExitTimeout,
}

thread_local! {
    static MODE: Cell<Mode> = const { Cell::new(Mode::Standard) };
    static SANDBOX: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

pub(super) mod env {
    use super::*;

    pub(crate) fn current_exe() -> io::Result<PathBuf> {
        if MODE.get() == Mode::WrongImage {
            return Ok(std::env::temp_dir());
        }
        std::env::current_exe()
    }

    pub(crate) fn args_os() -> impl Iterator<Item = OsString> {
        let args = match MODE.get() {
            Mode::BadRole => String::from("__write-device unknown"),
            Mode::MissingPid => String::from("__write-device inspect"),
            Mode::BadPid => String::from("__write-device write -1 invalid"),
            _ => std::env::var(PEER_ARGS).unwrap_or_default(),
        };
        std::iter::once(OsString::from("runfob-test")).chain(
            args.split_ascii_whitespace()
                .map(OsString::from)
                .collect::<Vec<_>>(),
        )
    }
}

// Read only our own elevation flag. Supply deterministic split-token outcomes
// independently of the account running the test suite.
pub(super) unsafe fn get_token_information(
    handle: HANDLE,
    class: i32,
    data: *mut c_void,
    size: u32,
    written: *mut u32,
) -> i32 {
    assert_eq!(class, TokenElevation);
    assert_eq!(size as usize, size_of::<TOKEN_ELEVATION>());
    // SAFETY: is_elevated passes a live handle and a writable TOKEN_ELEVATION.
    unsafe {
        let ok = Security::GetTokenInformation(handle, class, data, size, written);
        if MODE.get() == Mode::ShortElevation {
            *written = size - 1;
        }
        if ok != 0 && *written == size {
            (*data.cast::<TOKEN_ELEVATION>()).TokenIsElevated = u32::from(matches!(
                MODE.get(),
                Mode::Peer
                    | Mode::Stage
                    | Mode::DenyAcl
                    | Mode::Reparse
                    | Mode::BadRole
                    | Mode::MissingPid
                    | Mode::BadPid
            ));
        }
        ok
    }
}

pub(super) unsafe fn get_windows_directory(out: *mut u16, size: u32) -> u32 {
    if MODE.get() == Mode::NoWindowsDirectory {
        return 0;
    }
    if matches!(MODE.get(), Mode::Stage | Mode::DenyAcl | Mode::Reparse) {
        let path = SANDBOX.with_borrow(|p| wide(p.as_ref().expect("private test directory")));
        assert!(path.len() <= size as usize);
        // SAFETY: windows_directory allocated size UTF-16 code units.
        unsafe { out.copy_from_nonoverlapping(path.as_ptr(), path.len()) };
        return (path.len() - 1) as u32;
    }
    // SAFETY: forward the same buffer to the actual, read-only OS query.
    unsafe { SystemInformation::GetSystemWindowsDirectoryW(out, size) }
}

// Exercise the reparse-point refusal without granting symlink privileges.
pub(super) trait MetadataExt {
    fn file_attributes(&self) -> u32;
}

impl MetadataExt for std::fs::Metadata {
    fn file_attributes(&self) -> u32 {
        let flags = std::os::windows::fs::MetadataExt::file_attributes(self);
        if MODE.get() == Mode::Reparse {
            flags | FILE_ATTRIBUTE_REPARSE_POINT
        } else {
            flags
        }
    }
}

// Match the Win32 signature, but only inspect the arguments. Applying this
// protected DACL would deny a normal test account access to its own sandbox.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn set_security_info(
    handle: HANDLE,
    object: i32,
    flags: u32,
    owner: *mut c_void,
    group: *mut c_void,
    dacl: *const ACL,
    sacl: *const ACL,
) -> u32 {
    assert!(!handle.is_null());
    assert_eq!(object, SE_FILE_OBJECT);
    assert_eq!(
        flags,
        DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION
    );
    assert!(owner.is_null() && group.is_null() && sacl.is_null());
    // SAFETY: staging_root retains the descriptor through the call.
    assert_eq!(unsafe { (*dacl).AceCount }, 3);
    if MODE.get() == Mode::DenyAcl {
        ERROR_ACCESS_DENIED
    } else {
        assert!(MODE.get() == Mode::Stage);
        ERROR_SUCCESS
    }
}

pub(super) unsafe fn open_process(rights: u32, inherit: i32, pid: u32) -> HANDLE {
    if MODE.get() == Mode::NoProcess {
        // SAFETY: the last-error slot is local to this test thread.
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return null_mut();
    }
    // SAFETY: forward the requested, non-inheritable process handle query.
    unsafe { Threading::OpenProcess(rights, inherit, pid) }
}

pub(super) struct LaunchThread(std::thread::Builder);
impl LaunchThread {
    pub(super) fn new() -> Self {
        Self(std::thread::Builder::new())
    }

    pub(super) fn spawn<T: Send + 'static>(
        self,
        task: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<std::thread::JoinHandle<T>> {
        if MODE.get() == Mode::NoThread {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.0.spawn(task)
    }
}

pub(super) unsafe fn connect_named_pipe(
    pipe: HANDLE,
    overlapped: *mut windows_sys::Win32::System::IO::OVERLAPPED,
) -> i32 {
    let disconnected = MODE.get() == Mode::ChildExited;
    // SAFETY: connect passes the live, synchronous server and null OVERLAPPED.
    let result = unsafe { windows_sys::Win32::System::Pipes::ConnectNamedPipe(pipe, overlapped) };
    if disconnected {
        // On the first call after DisconnectNamedPipe, Win32 documents a
        // nonzero availability response. Wine skips straight to LISTENING.
        // Neither result proves that a client connected.
        assert!(
            result != 0
                || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_LISTENING as i32)
        );
        return 1;
    }
    result
}

pub(super) struct Instant(std::time::Instant);
impl Instant {
    pub(super) fn now() -> Self {
        Self(std::time::Instant::now())
    }
    pub(super) fn elapsed(&self) -> Duration {
        if MODE.get() == Mode::ConnectTimeout {
            Duration::from_secs(31)
        } else {
            self.0.elapsed()
        }
    }
}

pub(super) unsafe fn wait(handle: HANDLE, millis: u32) -> u32 {
    // SAFETY: the caller keeps the real process handle live through this call.
    let outcome = unsafe { Threading::WaitForSingleObject(handle, millis) };
    match (MODE.get(), millis) {
        (Mode::ChildExited, 25) | (Mode::ServerExited, 0) => WAIT_OBJECT_0,
        (Mode::ExitTimeout, 30_000) => WAIT_TIMEOUT,
        _ => outcome,
    }
}

unsafe fn string(ptr: *const u16) -> OsString {
    assert!(!ptr.is_null());
    let mut len = 0;
    // SAFETY: elevate supplies live, NUL-terminated buffers made by wide().
    unsafe {
        while *ptr.add(len) != 0 {
            len += 1;
        }
        OsString::from_wide(std::slice::from_raw_parts(ptr, len))
    }
}

pub(super) unsafe fn shell_execute(request: *mut SHELLEXECUTEINFOW) -> i32 {
    // SAFETY: elevate keeps request and all four wide strings alive.
    let request = unsafe { &mut *request };
    let (verb, path, args, dir) = unsafe {
        (
            string(request.lpVerb),
            string(request.lpFile),
            string(request.lpParameters),
            string(request.lpDirectory),
        )
    };
    assert_eq!(verb, "runas");
    assert_eq!(PathBuf::from(dir), windows_directory().unwrap());
    assert_eq!(request.cbSize as usize, size_of::<SHELLEXECUTEINFOW>());
    assert_eq!(request.fMask, SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS);
    assert_eq!(request.nShow, SW_HIDE);
    assert!(request.hProcess.is_null());
    if path == "simulate-shell-panic" {
        panic!("synthetic failure on the dedicated launch thread");
    }
    let test_exe = std::env::current_exe().unwrap();
    assert_eq!(PathBuf::from(path), test_exe);
    if args == "cancel" {
        // SAFETY: used only to simulate a declined OS prompt.
        unsafe { SetLastError(ERROR_CANCELLED) };
        return 0;
    }
    if args == "no-handle" {
        return 1;
    }
    let fields = args
        .to_str()
        .unwrap()
        .split_ascii_whitespace()
        .collect::<Vec<_>>();
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[0], "__write-device");
    assert!(matches!(fields[1], "inspect" | "write"));
    assert_eq!(fields[2], std::process::id().to_string());
    assert_eq!(fields[3].len(), 32);
    assert!(fields[3].bytes().all(|c| c.is_ascii_hexdigit()));

    // Do not forward the verb or any client-supplied filename. The dedicated
    // test is the only code executed by the peer.
    let child = Command::new(test_exe)
        .args(["--exact", "windows_ipc::fixtures::peer", "--test-threads=1"])
        .env(PEER_ARGS, args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    request.hProcess = child.into_raw_handle();
    1
}

#[test]
fn peer() -> Result<()> {
    if std::env::var_os(PEER_ARGS).is_none() {
        return Ok(());
    }
    MODE.set(Mode::Peer);
    // The test build of windows::inspect_roots only has synthetic storage
    // inventory. It exercises both production role dispatch paths safely.
    serve(|input, output| {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes)?;
        if &bytes == b"FAIL" {
            output.write_all(&bytes)?;
            bail!("simulate a nonzero helper exit");
        }
        ensure!(&bytes == b"PING");
        output.write_all(b"PONG")?;
        Ok(())
    })
}

#[test]
fn staging_is_private_and_an_acl_failure_removes_the_empty_directory() -> Result<()> {
    assert!(staging_root().is_err());
    assert!(
        crate::helper()
            .unwrap_err()
            .to_string()
            .contains("must run elevated")
    );
    MODE.set(Mode::BadRole);
    assert!(
        crate::helper()
            .unwrap_err()
            .to_string()
            .contains("invalid USB helper role")
    );
    MODE.set(Mode::MissingPid);
    assert!(
        crate::helper()
            .unwrap_err()
            .to_string()
            .contains("invalid USB helper invocation")
    );
    MODE.set(Mode::BadPid);
    assert!(crate::helper().unwrap_err().is::<std::num::ParseIntError>());
    MODE.set(Mode::ShortElevation);
    assert!(is_elevated().is_err());
    MODE.set(Mode::NoWindowsDirectory);
    assert!(windows_directory().is_err());

    let sandbox = tempfile::tempdir()?;
    SANDBOX.set(Some(sandbox.path().to_owned()));
    MODE.set(Mode::Stage);
    let dir = staging_root()?;
    assert_eq!(dir.path().parent(), Some(sandbox.path()));
    assert!(
        dir.path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("runfob-")
    );
    dir.close()?;
    MODE.set(Mode::Reparse);
    assert!(
        staging_root()
            .unwrap_err()
            .to_string()
            .contains("invalid USB staging directory")
    );
    assert!(sandbox.path().read_dir()?.next().is_none());
    MODE.set(Mode::DenyAcl);
    let err = staging_root().unwrap_err();
    assert!(
        err.to_string()
            .contains("cannot secure USB staging directory")
    );
    assert!(sandbox.path().read_dir()?.next().is_none());
    MODE.set(Mode::Standard);
    SANDBOX.set(None);
    Ok(())
}

#[test]
fn staging_permissions_give_the_owner_only_read_control() -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_ALL_ACCESS, READ_CONTROL};
    let descriptor = Descriptor::new(STAGING_ACL)?;
    let acl = descriptor.dacl()?;
    assert_eq!(acl.AceCount, 3);
    for (index, (sid, mask)) in [
        ("S-1-5-32-544", FILE_ALL_ACCESS), // Administrators
        ("S-1-5-18", FILE_ALL_ACCESS),     // LocalSystem
        ("S-1-3-4", READ_CONTROL),         // OWNER RIGHTS
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry = null_mut();
        // SAFETY: the OS-owned ACL is live throughout the test. GetAce
        // initializes entry with a pointer into this ACL on success.
        success(unsafe { Security::GetAce(acl, index as u32, &mut entry) })?;
        // SAFETY: inspect the common header before selecting the ACE layout.
        let header = unsafe { &*entry.cast::<Security::ACE_HEADER>() };
        assert_eq!(header.AceType, 0); // ACCESS_ALLOWED_ACE_TYPE
        assert_eq!(
            u32::from(header.AceFlags),
            Security::CONTAINER_INHERIT_ACE | Security::OBJECT_INHERIT_ACE
        );
        assert!(usize::from(header.AceSize) >= size_of::<Security::ACCESS_ALLOWED_ACE>());
        let ace = entry.cast::<Security::ACCESS_ALLOWED_ACE>();
        // SAFETY: the checked allow ACE contains its trustee SID at SidStart.
        // ConvertStringSidToSidW allocates a separate reference SID via LocalAlloc.
        unsafe {
            assert_eq!((*ace).Mask, mask);
            let mut reference = null_mut();
            success(Security::Authorization::ConvertStringSidToSidW(
                wide(sid).as_ptr(),
                &mut reference,
            ))?;
            let equal = Security::EqualSid((&raw mut (*ace).SidStart).cast(), reference);
            LocalFree(reference);
            assert_ne!(equal, 0, "unexpected trustee {index}");
        }
    }
    Ok(())
}

#[test]
fn refuse_an_unverified_server_and_clients_that_never_connect() -> Result<()> {
    let pid = std::process::id();
    let name = pipe_name(Role::Write, pid, &nonce()?)?;
    let listener = make_pipe(&name)?;
    let client = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .open(&name)?;
    let process = verify_server(&client, pid)?;
    connect(&listener, &process)?;
    let other: OwnedHandle = tempfile::tempfile()?.into();
    assert!(verify_client(&listener, &other).is_err());
    for mode in [Mode::NoProcess, Mode::WrongImage, Mode::ServerExited] {
        MODE.set(mode);
        assert!(verify_server(&client, pid).is_err());
    }
    MODE.set(Mode::Standard);
    assert!(connect(&tempfile::tempfile()?, &process).is_err());
    // The first nonblocking call on a disconnected instance can report
    // availability without a client. Neither availability nor listening grants
    // permission to transfer any data.
    // SAFETY: this test owns both connected endpoints and the process handle.
    unsafe {
        success(windows_sys::Win32::System::Pipes::DisconnectNamedPipe(
            listener.as_raw_handle(),
        ))?;
        success(SetNamedPipeHandleState(
            listener.as_raw_handle(),
            &PIPE_NOWAIT,
            null(),
            null(),
        ))?;
    }
    drop(client);
    MODE.set(Mode::ChildExited);
    assert!(
        connect(&listener, &process)
            .unwrap_err()
            .to_string()
            .contains("exited before")
    );
    MODE.set(Mode::ConnectTimeout);
    assert!(
        connect(&listener, &process)
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    MODE.set(Mode::Standard);
    Ok(())
}

fn ping(output: &mut dyn Write, input: &mut dyn Read) -> Result<()> {
    output.write_all(b"PING")?;
    let mut reply = [0; 4];
    input.read_exact(&mut reply)?;
    ensure!(&reply == b"PONG");
    Ok(())
}

#[test]
fn reusable_inventory_session_and_one_shot_writer_are_distinct() -> Result<()> {
    let exe = env::current_exe()?;
    let roots = [ROOT.to_owned()];
    MODE.set(Mode::Peer);
    assert!(inspect(&roots).is_err());
    MODE.set(Mode::Standard);
    let active = || {
        let locked = INSPECTOR.lock().unwrap();
        let session = locked.as_ref().unwrap();
        // SAFETY: the session guard keeps the child's process handle valid.
        unsafe { GetProcessId(session.child.as_raw_handle()) }
    };
    let first = inspect(&roots)?;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].serial, "LABX1234");
    let inspector = active();
    assert_ne!(inspector, 0);
    assert_ne!(inspector, std::process::id());
    assert!(inspect(&[ROOT.replace("000001}", "000002}")])?.is_empty());
    assert_eq!(active(), inspector);
    assert!(inspect(&[]).is_err());
    assert!(INSPECTOR.lock().unwrap().is_none());
    assert_eq!(inspect(&roots)?, first);
    (crate::SYSTEM.launch)(&exe, &mut ping)?;
    assert!(INSPECTOR.lock().unwrap().is_none());

    let err = (crate::SYSTEM.launch)(&exe, &mut |out, input| {
        out.write_all(b"FAIL")?;
        let mut reply = [0; 4];
        input.read_exact(&mut reply)?;
        ensure!(&reply == b"FAIL");
        Ok(())
    })
    .unwrap_err();
    assert!(err.to_string().contains("exit code"));
    let err =
        (crate::SYSTEM.launch)(&exe, &mut |_, _| bail!("parent cancelled transfer")).unwrap_err();
    assert_eq!(err.to_string(), "parent cancelled transfer");
    MODE.set(Mode::ExitTimeout);
    let err = (crate::SYSTEM.launch)(&exe, &mut ping).unwrap_err();
    assert!(err.to_string().contains("did not exit cleanly"));
    MODE.set(Mode::Standard);

    // A panic while a caller holds the session lock must stop reuse.
    let poisoned = std::panic::catch_unwind(|| {
        let _held = INSPECTOR.lock().unwrap();
        panic!("synthetic inventory abort");
    });
    let result = inspect(&roots);
    let cancelled = (crate::SYSTEM.launch)(&exe, &mut |_, _| bail!("transfer abandoned"));
    INSPECTOR.clear_poison();
    assert_eq!(cancelled.unwrap_err().to_string(), "transfer abandoned");
    assert!(poisoned.is_err());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("inventory session stopped")
    );
    Ok(())
}

#[test]
fn cancelled_launch_wrong_path_and_missing_process_handle_do_not_transfer() -> Result<()> {
    let exe = env::current_exe()?;
    let wrong = tempfile::NamedTempFile::new()?;
    assert!((crate::SYSTEM.launch)(wrong.path(), &mut ping).is_err());
    assert!(
        elevate(&exe, "cancel")
            .unwrap_err()
            .to_string()
            .contains("did not start")
    );
    assert!(
        elevate(&exe, "no-handle")
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
    let error = start("simulate-shell-panic".into(), Role::Write)
        .err()
        .unwrap();
    assert!(error.to_string().contains("elevation thread stopped"));
    MODE.set(Mode::NoThread);
    let unavailable = start(exe, Role::Write).err().unwrap();
    assert_eq!(
        unavailable.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::WouldBlock
    );
    MODE.set(Mode::Standard);
    Ok(())
}
