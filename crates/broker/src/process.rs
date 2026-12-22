//! Drop process privileges before exec. The live OS provisions the dedicated
//! account and allows no direct broker socket connections from the filesystem.
use anyhow::{Context, Result, ensure};
use nix::unistd::{self, Group, User};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

const ACCOUNT: &str = "runfob-broker";

pub(super) struct Identity {
    uid: u32,
    gid: u32,
}

impl Identity {
    pub(super) fn dedicated() -> Result<Self> {
        Self::check(User::from_name(ACCOUNT)?, Group::from_name(ACCOUNT)?)
    }

    fn check(user: Option<User>, group: Option<Group>) -> Result<Self> {
        let user = user.context("Missing runfob-broker system user")?;
        let group = group.context("Missing runfob-broker system group")?;
        ensure!(
            !user.uid.is_root() && user.gid.as_raw() > 0 && user.gid == group.gid,
            "Unsafe runfob-broker account"
        );
        Ok(Self {
            uid: user.uid.as_raw(),
            gid: user.gid.as_raw(),
        })
    }

    #[cfg(test)]
    pub(super) fn current() -> Self {
        // Mirror the production lookup before fork. On Darwin, forking while
        // another test initializes the system account service can abort a child.
        let account = User::from_uid(unistd::getuid()).unwrap().unwrap();
        Self {
            uid: account.uid.as_raw(),
            gid: unistd::getgid().as_raw(),
        }
    }

    fn verify(&self, socket: UnixStream) -> Result<UnixStream> {
        // SAFETY: size zero queries the number of groups without writing to memory.
        let supplementary = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
        let allowed = unistd::getuid().as_raw() == self.uid
            && unistd::geteuid().as_raw() == self.uid
            && unistd::getgid().as_raw() == self.gid
            && unistd::getegid().as_raw() == self.gid
            && supplementary == 0;
        #[cfg(target_os = "linux")]
        let allowed = {
            use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
            let peer = getsockopt(&socket, PeerCredentials)?;
            allowed && peer.uid() == 0 && peer.pid() == unistd::getppid().as_raw()
        };
        allowed
            .then_some(socket)
            .context("Invalid broker identity or parent")
    }
}

pub(super) fn spawn(mut command: Command, identity: Identity) -> Result<(Child, UnixStream)> {
    let (parent, child) = UnixStream::pair()?;
    command
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::from(OwnedFd::from(child)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // CommandExt::uid also drops supplementary groups.
        .gid(identity.gid)
        .uid(identity.uid);
    #[cfg(target_os = "linux")]
    // SAFETY: this pre-exec hook makes one raw syscall, with no locks or allocations.
    // The close-on-exec flag preserves Rust's own exec failure notification pipe.
    unsafe {
        command.pre_exec(protect_fds);
    }
    #[cfg(not(target_os = "linux"))]
    {
        // macOS fixture hosts lack close_range. Mark any existing descriptors
        // close-on-exec without closing the child's exec failure pipe.
        // SAFETY: sysconf runs in the parent and accepts this constant.
        let limit = i32::try_from(unsafe { libc::sysconf(libc::_SC_OPEN_MAX) })?;
        ensure!(limit > 0, "Invalid descriptor limit");
        // SAFETY: only async-signal-safe fcntl calls run between fork and exec.
        unsafe {
            command.pre_exec(protect_fds(limit));
        }
    }
    Ok((command.spawn().context("Start GitHub broker")?, parent))
}

pub(super) fn inherited() -> Result<UnixStream> {
    check_socket(UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?))
}

fn check_socket(socket: UnixStream) -> Result<UnixStream> {
    ensure!(
        socket.local_addr()?.is_unnamed() && socket.peer_addr()?.is_unnamed(),
        "Expected an inherited socket pair"
    );
    Ok(socket)
}

#[cfg(not(target_os = "linux"))]
fn check_fd(result: nix::Result<i32>) -> io::Result<()> {
    match result {
        Ok(_) | Err(nix::errno::Errno::EBADF) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(target_os = "linux"))]
fn protect_fds(limit: i32) -> impl FnMut() -> io::Result<()> {
    move || {
        for fd in 3..limit {
            // SAFETY: F_SETFD takes an integer flag and touches no caller buffers.
            let result = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
            check_fd(nix::errno::Errno::result(result))?;
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn protect_fds() -> io::Result<()> {
    // SAFETY: close_range with CLOEXEC only marks descriptors; there are no
    // pointers or buffers. This runs between fork and exec.
    let result = unsafe {
        libc::syscall(
            libc::SYS_close_range,
            3u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    };
    nix::errno::Errno::result(result)
        .map(drop)
        .map_err(Into::into)
}

pub(super) fn authenticated() -> Result<UnixStream> {
    let socket = inherited()?;
    #[cfg(target_os = "linux")]
    {
        use nix::sys::{prctl, signal::Signal};
        prctl::set_no_new_privs()?;
        prctl::set_dumpable(false)?;
        // Do this after exec and the UID/GID change, which can clear pdeathsig.
        prctl::set_pdeathsig(Signal::SIGKILL)?;
    }
    Identity::dedicated()?.verify(socket)
}

#[cfg(test)]
mod tests;
