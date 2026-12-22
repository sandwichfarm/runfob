//! A child process with a dedicated PTY for its input, output and raw mode.
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::termios::{LocalModes, tcgetattr};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

pub struct Pty {
    child: Child,
    master: File,
    pub slave: File,
    pub bytes: Vec<u8>,
    checked: usize,
}

impl Pty {
    pub fn spawn(command: &mut Command) -> Self {
        let (mut master, mut slave) = (-1, -1);
        let mut size = libc::winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: openpty receives writable fd slots and a valid initial size,
        // with no optional name buffer or termios pointer.
        let rc = unsafe {
            libc::openpty(
                &raw mut master,
                &raw mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        };
        assert_eq!(rc, 0);
        // SAFETY: openpty succeeded and returned two distinct, owned fds.
        let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
        for file in [&master, &slave] {
            rustix::io::fcntl_setfd(file, rustix::io::FdFlags::CLOEXEC).unwrap();
        }
        let child = command
            .env("TERM", "linux")
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave.try_clone().unwrap())
            .spawn()
            .unwrap();
        Self {
            child,
            master,
            slave,
            bytes: Vec::new(),
            checked: 0,
        }
    }

    pub fn send(&mut self, keys: &[u8]) {
        self.master.write_all(keys).unwrap();
    }

    pub fn expect(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if let Some(pos) = self.bytes[self.checked..]
                .windows(text.len())
                .position(|w| w == text.as_bytes())
            {
                self.checked += pos + text.len();
                return;
            }
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            let timeout = Timespec::try_from(Duration::from_millis(100)).unwrap();
            if poll(&mut fds, Some(&timeout)).unwrap() == 0 {
                continue;
            }
            let mut data = [0; 8192];
            let n = self.master.read(&mut data).unwrap();
            self.bytes.extend_from_slice(&data[..n]);
        }
        panic!(
            "Missing terminal text {text:?} in {:?}",
            String::from_utf8_lossy(&self.bytes[self.checked..])
        );
    }

    pub fn stop(&mut self) {
        // SAFETY: the target is our own live child, with an unambiguous PID.
        let rc = unsafe { libc::kill(self.child.id() as i32, libc::SIGTERM) };
        assert_eq!(rc, 0);
        self.expect("\x1b[?1049l");
        self.exited();
    }

    pub fn exited(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        assert!(
            tcgetattr(&self.slave)
                .unwrap()
                .local_modes
                .contains(LocalModes::ECHO | LocalModes::ICANON)
        );
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
