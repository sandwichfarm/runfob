//! A single PTY child can emulate kernel replies on its own thread. No global
//! interception, device access or changes to the console executable.
use super::{Fixed, Variable};
use std::{any::Any, cell::Cell};

thread_local! {
    static WIDTH: Cell<u32> = const { Cell::new(0) };
    static GRAPHICS: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn resize(width: u32) {
    WIDTH.set(width);
}

pub(crate) fn graphics() -> bool {
    GRAPHICS.get()
}

/// Safety: just like the kernel interface, the pointer for a read request
/// must point to a live, writable instance of the expected result type.
pub(crate) unsafe fn ioctl(fd: i32, command: u32, arg: impl Any) -> i32 {
    let width = WIDTH.get();
    if width == 0 {
        return -1;
    }
    let arg = &arg as &dyn Any;
    match command {
        0x5603 => {
            assert_eq!(fd, libc::STDIN_FILENO);
            let active = *arg.downcast_ref::<*mut u16>().unwrap();
            // SAFETY: this is the first field of the caller's vt_stat.
            unsafe { active.write(1) };
        }
        0x4b3a => {
            assert_eq!(fd, libc::STDIN_FILENO);
            let mode = *arg.downcast_ref::<i32>().unwrap();
            assert!(matches!(mode, 0 | 1));
            GRAPHICS.set(mode == 1);
        }
        0x4602 => {
            let out = *arg.downcast_ref::<*mut Fixed>().unwrap();
            let fixed = Fixed {
                stride: width * 4,
                memory_len: 480 * width * 4,
                visual: 2,
                ..Fixed::default()
            };
            // SAFETY: the typed pointer was provided for FBIOGET_FSCREENINFO.
            unsafe { out.write(fixed) };
        }
        0x4600 => {
            let out = *arg.downcast_ref::<*mut Variable>().unwrap();
            let mut variable = super::fixture().1;
            variable.width = width;
            variable.virtual_width = width;
            variable.height = 480;
            variable.virtual_height = 480;
            variable.x_offset = 0;
            variable.y_offset = 0;
            // SAFETY: the typed pointer was provided for FBIOGET_VSCREENINFO.
            unsafe { out.write(variable) };
        }
        _ => panic!("unexpected ioctl {command:#x}"),
    }
    0
}
