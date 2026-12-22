//! Elevate the write operation with the normal Windows UAC consent dialog.
//! On hosts that deny storage inventory, a separate read-only session can
//! enumerate disks. That session cannot enter the writer or stage any files.
//! The parent creates one local named pipe *before* starting the helper. Only a
//! role, PID and random rendezvous name appear on the command line. The helper uses
//! anonymous security QoS so the client token cannot be impersonated upstream.
use crate::{Device, windows};
use anyhow::{Context, Result, bail, ensure};
#[cfg(test)]
mod fixtures;
#[cfg(test)]
use fixtures::{
    Instant, LaunchThread, MetadataExt, connect_named_pipe as ConnectNamedPipe, env,
    get_token_information as GetTokenInformation,
    get_windows_directory as GetSystemWindowsDirectoryW, open_process as OpenProcess,
    set_security_info as SetSecurityInfo, shell_execute as ShellExecuteExW,
    wait as WaitForSingleObject,
};
#[cfg(not(test))]
use std::{env, os::windows::fs::MetadataExt, thread::Builder as LaunchThread, time::Instant};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::Mutex,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, ERROR_SUCCESS, INVALID_HANDLE_VALUE, LocalFree,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::{
        ACL,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        },
        Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_FIRST_PIPE_INSTANCE,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, PIPE_ACCESS_DUPLEX,
        SECURITY_ANONYMOUS, WRITE_DAC,
    },
    System::{
        Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
        Pipes::{
            CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
            PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS, PIPE_WAIT, SetNamedPipeHandleState,
        },
        Threading::{
            GetCurrentProcess, GetExitCodeProcess, GetProcessId, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
        },
    },
    UI::{
        Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
        WindowsAndMessaging::SW_HIDE,
    },
};
#[cfg(not(test))]
use windows_sys::Win32::{
    Security::{Authorization::SetSecurityInfo, GetTokenInformation},
    System::{
        Pipes::ConnectNamedPipe,
        SystemInformation::GetSystemWindowsDirectoryW,
        Threading::{OpenProcess, WaitForSingleObject},
    },
    UI::Shell::ShellExecuteExW,
};

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn success(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn new(sddl: &str) -> io::Result<Self> {
        let mut descriptor = null_mut();
        // SAFETY: this API allocates the descriptor and initializes the out
        // parameter only on success. The returned guard owns that allocation.
        success(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        })?;
        Ok(Self(descriptor))
    }

    fn dacl(&self) -> Result<&ACL> {
        let mut present = 0;
        let mut defaulted = 0;
        let mut acl = null_mut();
        // SAFETY: these are writable out-parameters. The ACL belongs to self.
        success(unsafe {
            GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted)
        })?;
        ensure!(
            present != 0 && defaulted == 0,
            "missing explicit staging ACL"
        );
        // SAFETY: the OS returned an ACL in our live security descriptor. This
        // reference cannot outlive self. A null ACL would grant unrestricted access.
        unsafe { acl.as_ref() }.context("null staging ACL")
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: ConvertStringSecurityDescriptorToSecurityDescriptorW uses LocalAlloc.
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn is_elevated() -> Result<bool> {
    let mut raw = null_mut();
    // SAFETY: the pseudo handle is valid for this process and raw is writable.
    success(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) })?;
    // SAFETY: a successful OpenProcessToken transfers one token handle to us.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0;
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: the buffer matches TokenElevation and the handle remains open.
    success(unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size,
            &mut returned,
        )
    })?;
    ensure!(returned == size, "unexpected Windows elevation response");
    Ok(elevation.TokenIsElevated != 0)
}

pub(super) fn windows_directory() -> Result<PathBuf> {
    let mut buf = vec![0u16; 32768];
    // SAFETY: the buffer is writable for exactly the declared number of characters.
    let size = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    ensure!(
        size > 0 && size < buf.len(),
        "cannot resolve the Windows directory"
    );
    Ok(PathBuf::from(OsString::from_wide(&buf[..size])))
}

const STAGING_ACL: &str = "D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;RC;;;OW)";

/// Shared with the unprivileged capacity check. Resolves the volume only.
pub(crate) fn staging_parent() -> Result<PathBuf> {
    windows_directory()
}

pub(crate) fn staging_root() -> Result<tempfile::TempDir> {
    ensure!(is_elevated()?, "the USB helper must run elevated");
    // Do not accept TEMP/TMP, a user profile or a path sent over the pipe. Use
    // the protected OS root, which a standard user cannot populate or redirect.
    // No bytes are staged until the child directory's private DACL is in place.
    let dir = tempfile::Builder::new()
        .prefix("runfob-")
        .rand_bytes(24)
        .tempdir_in(staging_parent()?)?;
    // Explicit owner rights prevent a split-token user from getting an
    // implicit WRITE_DAC permission through the unelevated half of the token.
    let acl = Descriptor::new(STAGING_ACL)?;
    let handle = OpenOptions::new()
        .access_mode(WRITE_DAC | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .open(dir.path())?;
    let info = handle.metadata()?;
    ensure!(
        info.is_dir() && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "invalid USB staging directory"
    );
    // SAFETY: operate on the checked directory handle without sharing delete
    // access. Owner, group and audit ACL are unchanged. acl lives until return.
    let status = unsafe {
        SetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl.dacl()?,
            null(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32))
            .context("cannot secure USB staging directory");
    }
    Ok(dir)
}

fn nonce() -> Result<String> {
    let mut bytes = [0u8; 16];
    // SAFETY: the system-preferred RNG uses no provider handle and fills bytes.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    ensure!(status >= 0, "cannot generate a unique helper pipe");
    Ok(hex::encode(bytes))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Inspect,
    Write,
}

impl Role {
    fn name(self) -> &'static str {
        match self {
            Self::Inspect => "inspect",
            Self::Write => "write",
        }
    }
}

fn pipe_name(role: Role, server: u32, nonce: &str) -> Result<String> {
    ensure!(
        server != 0 && nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid local USB helper arguments"
    );
    Ok(format!(r"\\.\pipe\runfob-{}-{server}-{nonce}", role.name()))
}

fn make_pipe(name: &str) -> Result<File> {
    // OW is the owner, BA the elevated administrators group and SY LocalSystem.
    // In particular, omit the default read ACE for Everyone and anonymous users.
    let acl = Descriptor::new("D:P(A;;GA;;;OW)(A;;GA;;;BA)(A;;GA;;;SY)")?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: acl.0,
        bInheritHandle: 0,
    };
    // SAFETY: all pointers remain valid through CreateNamedPipeW. Only the first
    // instance is permitted, and kernel-level rejection excludes remote peers.
    let raw = unsafe {
        CreateNamedPipeW(
            wide(name).as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            65536,
            65536,
            0,
            &attributes,
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: the synchronous handle is newly owned and closed by File.
    Ok(unsafe { File::from_raw_handle(raw) })
}

fn elevate(exe: &Path, args: &str) -> Result<OwnedHandle> {
    let exe = wide(exe);
    let params = wide(args);
    let verb = wide("runas");
    let cwd = wide(windows_directory()?);
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: exe.as_ptr(),
        lpParameters: params.as_ptr(),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: this runs on a dedicated thread because the original WMI query
    // can initialize COM with another apartment. Every successful init is paired.
    let result = unsafe {
        CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    ensure!(result >= 0, "cannot initialize Windows shell services");
    // SAFETY: all pointers in request reference live NUL-terminated buffers.
    let launched = success(unsafe { ShellExecuteExW(&mut request) });
    // SAFETY: this thread successfully called CoInitializeEx above.
    unsafe { CoUninitialize() };
    launched.context("Windows did not start the elevated USB helper")?;
    ensure!(
        !request.hProcess.is_null(),
        "missing USB helper process handle"
    );
    // SAFETY: SEE_MASK_NOCLOSEPROCESS transfers the handle to this caller.
    Ok(unsafe { OwnedHandle::from_raw_handle(request.hProcess) })
}

fn verify_client(pipe: &File, process: &OwnedHandle) -> Result<()> {
    let mut remote = 0;
    // SAFETY: both handles remain alive and remote is writable.
    let expected = unsafe { GetProcessId(process.as_raw_handle()) };
    success(unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut remote) })?;
    ensure!(
        remote != 0 && expected == remote,
        "unexpected process on the USB helper pipe"
    );
    Ok(())
}

fn connect(pipe: &File, child: &OwnedHandle) -> Result<()> {
    let start = Instant::now();
    loop {
        // PIPE_NOWAIT is only used for startup. A nonzero result means the pipe
        // is available. ERROR_PIPE_CONNECTED proves a synchronous client joined.
        // SAFETY: ConnectNamedPipe accepts null OVERLAPPED for this synchronous handle.
        if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), null_mut()) } == 0 {
            let err = io::Error::last_os_error();
            match err.raw_os_error().map(|n| n as u32) {
                Some(ERROR_PIPE_CONNECTED) => break,
                Some(ERROR_PIPE_LISTENING) => (),
                _ => return Err(err.into()),
            }
        }
        ensure!(
            start.elapsed() < Duration::from_secs(30),
            "USB helper connection timed out"
        );
        // SAFETY: the child process handle is held throughout the wait.
        ensure!(
            unsafe { WaitForSingleObject(child.as_raw_handle(), 25) } == WAIT_TIMEOUT,
            "the USB helper exited before connecting"
        );
    }
    verify_client(pipe, child)?;
    // SAFETY: PIPE_WAIT selects ordinary blocking reads and writes for both callbacks.
    success(unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_WAIT, null(), null()) })?;
    Ok(())
}

fn verify_server(pipe: &File, server: u32) -> Result<OwnedHandle> {
    let mut pid = 0;
    // SAFETY: pipe is open and the Win32 call writes exactly one process id.
    success(unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) })?;
    ensure!(pid == server && pid != 0, "unexpected USB pipe server");
    // SAFETY: the returned process handle is checked for null before taking ownership.
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    if raw.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: OpenProcess returned a fresh, owned process handle.
    let parent = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut name = vec![0u16; 32768];
    let mut length = name.len() as u32;
    // SAFETY: name is writable for length UTF-16 units. The guard keeps the PID
    // bound to this process through the entire request, including the callback.
    success(unsafe {
        QueryFullProcessImageNameW(parent.as_raw_handle(), 0, name.as_mut_ptr(), &mut length)
    })?;
    let path = PathBuf::from(OsString::from_wide(&name[..length as usize]));
    ensure!(
        path.canonicalize()? == env::current_exe()?.canonicalize()?,
        "USB pipe server is not the setup application"
    );
    // SAFETY: the parent handle has SYNCHRONIZE access.
    ensure!(
        unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } == WAIT_TIMEOUT,
        "USB setup process exited"
    );
    Ok(parent)
}

struct Session {
    pipe: File,
    child: OwnedHandle,
}

fn start(current: PathBuf, role: Role) -> Result<Session> {
    let pid = std::process::id();
    let nonce = nonce()?;
    let pipe = make_pipe(&pipe_name(role, pid, &nonce)?)?;
    let args = format!("__write-device {} {pid} {nonce}", role.name());
    let child = LaunchThread::new()
        .spawn(move || elevate(&current, &args))?
        .join()
        .map_err(|_| anyhow::anyhow!("Windows elevation thread stopped"))??;
    connect(&pipe, &child)?;
    Ok(Session { pipe, child })
}

// Keep a single authenticated read-only helper for selection, source checks
// and the final pre-commit recheck. The parent owns the only server handle.
// Closing it (including process termination) ends the helper's read loop.
static INSPECTOR: Mutex<Option<Session>> = Mutex::new(None);

pub(crate) fn inspect(roots: &[String]) -> Result<Vec<Device>> {
    ensure!(
        !is_elevated()?,
        "Windows denied storage access even as administrator"
    );
    let mut slot = INSPECTOR
        .lock()
        .map_err(|_| anyhow::anyhow!("inventory session stopped"))?;
    let session = match slot.as_ref() {
        Some(active) => active,
        None => slot.insert(start(env::current_exe()?, Role::Inspect)?),
    };
    let response = windows::probe::request(roots, &mut &session.pipe, &mut &session.pipe);
    if response.is_err() {
        slot.take();
    }
    response
}

pub(crate) fn launch(
    exe: &Path,
    transfer: impl FnOnce(&mut dyn Write, &mut dyn Read) -> Result<()>,
) -> Result<()> {
    let current = env::current_exe()?;
    ensure!(
        current.canonicalize()? == exe.canonicalize()?,
        "invalid USB helper executable"
    );
    let Session { pipe, child } = start(current, Role::Write)?;
    let result = transfer(&mut &pipe, &mut &pipe);
    if let Ok(mut slot) = INSPECTOR.lock() {
        slot.take();
    }
    // Closing before waiting also unblocks a child awaiting an incomplete request.
    drop(pipe);
    // SAFETY: the process handle from ShellExecuteExW is still live.
    let wait = unsafe { WaitForSingleObject(child.as_raw_handle(), 30_000) };
    result?;
    ensure!(wait == WAIT_OBJECT_0, "the USB helper did not exit cleanly");
    let mut code = 0;
    // SAFETY: code points to a writable DWORD and the process has terminated.
    success(unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut code) })?;
    ensure!(code == 0, "USB helper failed with exit code {code}");
    Ok(())
}

pub(crate) fn serve(
    handler: impl FnOnce(&mut dyn Read, &mut dyn Write) -> Result<()>,
) -> Result<()> {
    ensure!(is_elevated()?, "the USB helper must run elevated");
    let (role, pipe, _parent) = open_server(env::args_os().skip(2))?;
    match role {
        Role::Inspect => windows::probe::serve(&mut &pipe, &mut &pipe, windows::inspect_roots),
        Role::Write => handler(&mut &pipe, &mut &pipe),
    }
}

fn open_server(mut args: impl Iterator<Item = OsString>) -> Result<(Role, File, OwnedHandle)> {
    let role = match args.next().as_deref().and_then(OsStr::to_str) {
        Some("write") => Role::Write,
        Some("inspect") => Role::Inspect,
        _ => bail!("invalid USB helper role"),
    };
    let (Some(pid), Some(nonce), None) = (args.next(), args.next(), args.next()) else {
        bail!("invalid USB helper invocation");
    };
    let server = pid
        .to_str()
        .context("missing setup process id")?
        .parse::<u32>()?;
    let name = pipe_name(role, server, nonce.to_str().context("invalid pipe name")?)?;
    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_ANONYMOUS)
        .open(name)?;
    let parent = verify_server(&pipe, server)?;
    Ok((role, pipe, parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_helper_arguments_before_connecting() {
        let id = nonce().unwrap();
        assert_eq!(id.len(), 32);
        assert!(pipe_name(Role::Inspect, 0, &id).is_err());
        assert!(pipe_name(Role::Write, 1, &id[..31]).is_err());
        assert!(pipe_name(Role::Write, 1, &format!(r"{}\x", &id[..30])).is_err());
        assert_ne!(
            pipe_name(Role::Write, 1, &id).unwrap(),
            pipe_name(Role::Inspect, 1, &id).unwrap()
        );
        for args in [
            vec![],
            vec!["other", "1", &id],
            vec!["inspect", "1"],
            vec!["inspect", "1", &id, "extra"],
            vec!["write", "-2", &id],
            vec!["write", "1", r"\\.\pipe\untrusted"],
        ] {
            assert!(open_server(args.into_iter().map(OsString::from)).is_err());
        }
    }

    #[test]
    fn local_named_pipe_authenticates_both_ends_without_elevation() -> Result<()> {
        // Use the test process as both peers. Never start the UAC helper in CI.
        let pid = std::process::id();
        let id = nonce()?;
        let name = pipe_name(Role::Inspect, pid, &id)?;
        let mut listener = make_pipe(&name)?;
        assert!(make_pipe(&name).is_err());
        let args = [
            OsString::from("inspect"),
            OsString::from(pid.to_string()),
            OsString::from(id),
        ];
        let (role, mut client, process) = open_server(args.into_iter())?;
        assert_eq!(role, Role::Inspect);
        connect(&listener, &process)?;
        assert!(verify_server(&client, 0).is_err());
        let mut received = [0; 4];
        client.write_all(b"ping")?;
        listener.read_exact(&mut received)?;
        assert_eq!(&received, b"ping");
        listener.write_all(b"pong")?;
        client.read_exact(&mut received)?;
        assert_eq!(&received, b"pong");
        Ok(())
    }

    #[test]
    fn staging_acl_is_valid_and_windows_root_is_absolute() -> Result<()> {
        assert!(staging_parent()?.is_absolute());
        assert!(Descriptor::new("invalid security descriptor").is_err());
        assert!(Descriptor::new("O:BA")?.dacl().is_err());
        assert_eq!(Descriptor::new(STAGING_ACL)?.dacl()?.AceCount, 3);
        Ok(())
    }
}
