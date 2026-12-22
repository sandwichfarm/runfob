//! fbdev presentation, independent of rasterization. Never set a video mode
//! or map device memory. Write only visible, changed bands of known formats.
use anyhow::{Result, ensure};
use std::io::{Seek, SeekFrom, Write};

// Layout from linux/fb.h. The padding and unsigned long fields are part of
// the kernel ABI. Keep the trailing fields even though we never set timings.
#[repr(C)]
#[derive(Default)]
struct Fixed {
    id: [u8; 16],
    memory_start: libc::c_ulong,
    memory_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    pan: [u16; 3],
    stride: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

#[repr(C)]
#[derive(Default)]
struct Variable {
    width: u32,
    height: u32,
    virtual_width: u32,
    virtual_height: u32,
    x_offset: u32,
    y_offset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    // Each bitfield is [offset, length, msb_right].
    red: [u32; 3],
    green: [u32; 3],
    blue: [u32; 3],
    alpha: [u32; 3],
    nonstandard: u32,
    timing_and_reserved: [u32; 19],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Fixed>() == 80);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Fixed>() == 68);
const _: () = assert!(size_of::<Variable>() == 160);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Rgb,
    Bgr,
    Rgb565,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    width: u32,
    height: u32,
    format: Format,
    pixel_bytes: usize,
    origin: u64,
    stride: u64,
}

impl Layout {
    fn new(f: &Fixed, v: &Variable) -> Result<Self> {
        ensure!(
            f.kind == 0 && f.visual == 2 && v.grayscale == 0 && v.nonstandard == 0,
            "Unsupported framebuffer type"
        );
        ensure!(
            v.width != 0 && v.height != 0 && u64::from(v.width) * u64::from(v.height) <= 10_000_000,
            "Unsupported framebuffer dimensions"
        );
        let format = match (v.bits_per_pixel, v.red, v.green, v.blue) {
            (24 | 32, [0, 8, 0], [8, 8, 0], [16, 8, 0]) => Format::Rgb,
            (24 | 32, [16, 8, 0], [8, 8, 0], [0, 8, 0]) => Format::Bgr,
            (16, [11, 5, 0], [5, 6, 0], [0, 5, 0]) => Format::Rgb565,
            _ => anyhow::bail!("Unsupported framebuffer pixel format"),
        };
        ensure!(
            v.alpha[1] == 0 || (v.bits_per_pixel == 32 && v.alpha == [24, 8, 0]),
            "Unsupported transparency channel"
        );
        let pixel = u64::from(v.bits_per_pixel / 8);
        let stride = u64::from(f.stride);
        let right = u64::from(v.x_offset) + u64::from(v.width);
        let bottom = u64::from(v.y_offset) + u64::from(v.height);
        ensure!(
            right <= u64::from(v.virtual_width) && bottom <= u64::from(v.virtual_height),
            "Invalid framebuffer viewport"
        );
        ensure!(
            right * pixel <= stride
                && (bottom - 1) * stride + right * pixel <= u64::from(f.memory_len),
            "Framebuffer viewport exceeds device bounds"
        );
        Ok(Self {
            width: v.width,
            height: v.height,
            format,
            pixel_bytes: pixel as usize,
            origin: u64::from(v.y_offset) * stride + u64::from(v.x_offset) * pixel,
            stride,
        })
    }

    fn encode_row(self, rgba: &[u8], native: &mut [u8]) {
        for (src, dst) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(native.chunks_exact_mut(self.pixel_bytes))
        {
            match self.format {
                Format::Rgb => dst.copy_from_slice(&src[..self.pixel_bytes]),
                Format::Bgr => {
                    let pixel = [src[2], src[1], src[0], src[3]];
                    dst.copy_from_slice(&pixel[..self.pixel_bytes]);
                }
                Format::Rgb565 => {
                    let rgb = (u16::from(src[0] >> 3) << 11)
                        | (u16::from(src[1] >> 2) << 5)
                        | u16::from(src[2] >> 3);
                    dst.copy_from_slice(&rgb.to_le_bytes());
                }
            }
        }
    }
}

struct Rows {
    layout: Layout,
    previous: Vec<u8>,
    native: Vec<u8>,
}

impl Rows {
    fn new(layout: Layout) -> Self {
        Self {
            layout,
            previous: Vec::new(),
            native: Vec::new(),
        }
    }

    fn present(&mut self, out: &mut (impl Seek + Write), rgba: &[u8]) -> Result<()> {
        let row_bytes = self.layout.width as usize * 4;
        ensure!(
            rgba.len() == row_bytes * self.layout.height as usize,
            "Unexpected frame size"
        );
        let first = self.previous.is_empty();
        self.previous.resize(rgba.len(), 0);
        let native_row = self.layout.width as usize * self.layout.pixel_bytes;
        // DRM fbdev emulation can turn a write of exactly one whole
        // scanline into a zero-width damage rectangle. Send several lines
        // per write, including a final singleton in the preceding band.
        // Never overwrite padding or offscreen pixels on a panned display.
        let packed = self.layout.stride == native_row as u64;
        let band = if packed {
            (64 * 1024 / native_row).max(2)
        } else {
            1
        };
        let height = self.layout.height as usize;
        let mut top = 0;
        while top < height {
            let mut end = (top + band).min(height);
            if packed && height - end == 1 {
                end += 1;
            }
            let pixels = &rgba[top * row_bytes..end * row_bytes];
            let old = &mut self.previous[top * row_bytes..end * row_bytes];
            if first || pixels != old {
                self.native.resize((end - top) * native_row, 0);
                self.layout.encode_row(pixels, &mut self.native);
                let offset = self.layout.origin + top as u64 * self.layout.stride;
                out.seek(SeekFrom::Start(offset))?;
                out.write_all(&self.native)?;
                old.copy_from_slice(pixels);
            }
            top = end;
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    #[cfg(test)]
    use super::tests::kernel::ioctl;
    use super::*;
    #[cfg(not(test))]
    use libc::ioctl;
    use runfob_gui::Renderer;
    use runfob_ui::Ui;
    use std::{fs::File, io, os::fd::AsRawFd};

    fn info(device: &File) -> Result<Layout> {
        let mut fixed = Fixed::default();
        let mut variable = Variable::default();
        // SAFETY: Linux FBIOGET_FSCREENINFO and FBIOGET_VSCREENINFO each write
        // to an initialized, repr(C), correctly sized integer-only structure.
        let ok = unsafe {
            ioctl(device.as_raw_fd(), 0x4602, &raw mut fixed) == 0
                && ioctl(device.as_raw_fd(), 0x4600, &raw mut variable) == 0
        };
        if !ok {
            return Err(io::Error::last_os_error().into());
        }
        Layout::new(&fixed, &variable)
    }

    pub fn foreground() -> bool {
        let mut state = [0u16; 3];
        // SAFETY: VT_GETSTATE fills a struct vt_stat (three unsigned shorts).
        let result = unsafe { ioctl(libc::STDIN_FILENO, 0x5603, state.as_mut_ptr()) };
        result == 0 && state[0] == 1
    }

    pub fn set_graphics(enable: bool) -> io::Result<()> {
        // SAFETY: KDSETMODE takes an integer KD_TEXT (0) or KD_GRAPHICS (1)
        // on the controlling virtual terminal. No memory is passed.
        let result = unsafe { ioctl(libc::STDIN_FILENO, 0x4b3a, i32::from(enable)) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Keep terminal ownership and layout queries on the same display
    /// throughout startup, redraws, mode changes and error recovery.
    pub(crate) trait Output: Seek + Write {
        fn layout(&self) -> Result<Layout>;
        fn active(&self) -> bool;
        fn switch(&self, enable: bool) -> io::Result<()>;
    }

    impl Output for File {
        fn layout(&self) -> Result<Layout> {
            info(self)
        }

        fn active(&self) -> bool {
            foreground()
        }

        fn switch(&self, enable: bool) -> io::Result<()> {
            set_graphics(enable)
        }
    }

    pub(crate) struct Graphics<D: Output = File> {
        device: D,
        renderer: Renderer,
        rows: Rows,
    }

    impl Graphics {
        pub fn open(path: &std::path::Path) -> Result<Self> {
            ensure!(foreground(), "tty1 is not active");
            Self::new(File::options().read(true).write(true).open(path)?)
        }
    }

    impl<D: Output> Graphics<D> {
        pub(super) fn new(device: D) -> Result<Self> {
            let layout = device.layout()?;
            eprintln!(
                "runfob-console: framebuffer {}x{}",
                layout.width, layout.height
            );
            let renderer = Renderer::new(layout.width, layout.height)?;
            let rows = Rows::new(layout);
            Ok(Self {
                device,
                renderer,
                rows,
            })
        }

        pub fn draw(&mut self, ui: &Ui) -> Result<()> {
            if !self.device.active() {
                self.rows.previous.clear();
                return Ok(());
            }
            ensure!(
                self.device.layout()? == self.rows.layout,
                "Framebuffer mode changed"
            );
            let first = self.rows.previous.is_empty();
            let rgba = self.renderer.render(ui);
            if first {
                self.device.switch(true)?;
            }
            self.rows.present(&mut self.device, rgba)?;
            if first {
                eprintln!("runfob-console: graphics ready");
            }
            Ok(())
        }
    }

    impl<D: Output> Drop for Graphics<D> {
        fn drop(&mut self) {
            let _ = self.device.switch(false);
        }
    }
}
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(test)]
mod tests;
#[cfg(all(test, target_os = "linux"))]
pub(crate) use tests::kernel;
