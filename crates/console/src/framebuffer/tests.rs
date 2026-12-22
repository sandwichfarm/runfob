use super::*;
use std::io::Cursor;

#[cfg(target_os = "linux")]
pub(crate) mod kernel;

fn fixture() -> (Fixed, Variable) {
    (
        Fixed {
            memory_len: 48,
            stride: 16,
            visual: 2,
            ..Fixed::default()
        },
        Variable {
            width: 2,
            height: 2,
            virtual_width: 4,
            virtual_height: 3,
            x_offset: 1,
            y_offset: 1,
            bits_per_pixel: 32,
            red: [16, 8, 0],
            green: [8, 8, 0],
            blue: [0, 8, 0],
            alpha: [24, 8, 0],
            ..Variable::default()
        },
    )
}

#[test]
fn presents_only_dirty_rows_with_padding_offsets_and_native_channels() {
    let (fixed, variable) = fixture();
    let mut rows = Rows::new(Layout::new(&fixed, &variable).unwrap());
    let mut fb = Cursor::new([42; 48]);
    let mut rgba = [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255];
    rows.present(&mut fb, &rgba).unwrap();
    assert_eq!(&fb.get_ref()[20..28], &[3, 2, 1, 255, 6, 5, 4, 255]);
    assert_eq!(&fb.get_ref()[36..44], &[9, 8, 7, 255, 12, 11, 10, 255]);
    assert!(
        fb.get_ref()[..20]
            .iter()
            .chain(&fb.get_ref()[28..36])
            .chain(&fb.get_ref()[44..])
            .all(|v| *v == 42)
    );
    fb.set_position(0);
    rows.present(&mut fb, &rgba).unwrap();
    assert_eq!(fb.position(), 0);
    rgba[0] = 22;
    rows.present(&mut fb, &rgba).unwrap();
    assert_eq!(fb.position(), 28);
    assert_eq!(fb.get_ref()[22], 22);
    assert!(rows.present(&mut fb, &rgba[..4]).is_err());
    rgba[0] = 42;
    assert!(rows.present(&mut Cursor::new([0; 1]), &rgba).is_err());
}

#[test]
fn rgb24_and_rgb565_preserve_borders_and_color_order() {
    let (fixed, mut v) = fixture();
    v.bits_per_pixel = 24;
    v.alpha = [0; 3];
    v.red = [0, 8, 0];
    v.blue = [16, 8, 0];
    let mut native = [0; 6];
    let rgba = [255, 0, 0, 255, 0, 255, 0, 255];
    Layout::new(&fixed, &v)
        .unwrap()
        .encode_row(&rgba, &mut native);
    assert_eq!(native, [255, 0, 0, 0, 255, 0]);
    v.bits_per_pixel = 16;
    v.red = [11, 5, 0];
    v.green = [5, 6, 0];
    v.blue = [0, 5, 0];
    Layout::new(&fixed, &v)
        .unwrap()
        .encode_row(&rgba, &mut native[..4]);
    assert_eq!(&native[..4], &[0, 248, 224, 7]);
}

#[test]
fn rejects_invalid_formats_geometry_and_short_backing_memory() {
    let (mut f, mut v) = fixture();
    v.red[2] = 1;
    assert!(Layout::new(&f, &v).is_err());
    v.red[2] = 0;
    v.grayscale = 1;
    assert!(Layout::new(&f, &v).is_err());
    v.grayscale = 0;
    v.width = 0;
    assert!(Layout::new(&f, &v).is_err());
    v.width = 2;
    v.alpha = [0, 8, 0];
    assert!(Layout::new(&f, &v).is_err());
    v.alpha = [0; 3];
    v.x_offset = u32::MAX;
    assert!(Layout::new(&f, &v).is_err());
    v.x_offset = 1;
    f.stride = 11;
    assert!(Layout::new(&f, &v).is_err());
    f.stride = 16;
    f.memory_len = 43;
    assert!(Layout::new(&f, &v).is_err());
    f.memory_len = 44;
    assert!(Layout::new(&f, &v).is_ok());
}

#[test]
fn tightly_packed_rows_are_written_contiguously() {
    let (mut f, mut v) = fixture();
    f.stride = 8;
    v.x_offset = 0;
    v.y_offset = 0;
    let mut rows = Rows::new(Layout::new(&f, &v).unwrap());
    let mut fb = Cursor::new(Vec::new());
    rows.present(&mut fb, &[255; 16]).unwrap();
    assert_eq!(fb.into_inner(), vec![255; 16]);
}

#[test]
fn losing_the_device_before_a_write_aborts_the_frame() {
    struct Removed;
    impl Write for Removed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            panic!("must not write when the device rejected our offset")
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Seek for Removed {
        fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
            Err(std::io::ErrorKind::NotFound.into())
        }
    }
    let (fixed, variable) = fixture();
    let mut rows = Rows::new(Layout::new(&fixed, &variable).unwrap());
    let err = rows.present(&mut Removed, &[255; 16]).unwrap_err();
    assert_eq!(
        err.downcast::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[test]
fn drm_updates_are_multiline_even_for_a_single_dirty_scanline_and_remainder() {
    // Same 1280x800 32-bpp stride as a QEMU Bochs DRM device, with
    // a final one-row remainder to exercise the band boundary.
    const STRIDE: usize = 1280 * 4;
    const HEIGHT: usize = 805;
    #[derive(Default)]
    struct Device {
        fb: Cursor<Vec<u8>>,
        writes: Vec<(usize, usize)>,
    }
    impl Write for Device {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let start = self.fb.position() as usize;
            let end = start + data.len();
            // Linux's drm_fb_helper_memory_range_to_clip reduces x2 to
            // (end % stride) * 8 / bpp for a single scanline.
            if end.div_ceil(STRIDE) - start / STRIDE == 1 && end.is_multiple_of(STRIDE) {
                panic!("DRM would discard this zero-width damage rectangle");
            }
            self.writes.push((start, end));
            self.fb.write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Seek for Device {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.fb.seek(pos)
        }
    }
    let mut device = Device::default();
    let mut rgba = vec![255; STRIDE * HEIGHT];
    let mut rows = Rows::new(Layout {
        width: 1280,
        height: HEIGHT as u32,
        format: Format::Rgb,
        pixel_bytes: 4,
        origin: 0,
        stride: STRIDE as u64,
    });
    rows.present(&mut device, &rgba).unwrap();
    assert_eq!(device.fb.get_ref(), &rgba);
    assert!(device.writes.len() > 1);
    device.writes.clear();
    rows.present(&mut device, &rgba).unwrap();
    assert!(device.writes.is_empty());
    *rgba.last_mut().unwrap() = 0;
    rows.present(&mut device, &rgba).unwrap();
    assert_eq!(device.writes.len(), 1);
    assert_eq!(device.writes[0].1, rgba.len());
    assert_eq!(device.fb.get_ref(), &rgba);

    // A replacement viewport can be narrower while retaining the same
    // stride. Reject stale frames and preserve every padding byte.
    let mut inset = Rows::new(Layout {
        width: 1279,
        ..rows.layout
    });
    assert!(inset.present(&mut device, &rgba).is_err());
    inset
        .present(&mut device, &vec![17; (STRIDE - 4) * HEIGHT])
        .unwrap();
    for (old, new) in rgba
        .as_chunks::<STRIDE>()
        .0
        .iter()
        .zip(device.fb.get_ref().as_chunks::<STRIDE>().0)
    {
        assert!(new[..STRIDE - 4].iter().all(|v| *v == 17));
        assert_eq!(&new[STRIDE - 4..], &old[STRIDE - 4..]);
    }
}

#[cfg(target_os = "linux")]
mod virtual_terminal {
    use super::*;
    use runfob_ui::{Panel, Ui};
    use std::cell::{Cell, RefCell};
    use std::io;

    struct Monitor {
        active: Cell<bool>,
        mode: Cell<Layout>,
        switches: RefCell<Vec<bool>>,
        bytes: RefCell<Cursor<Vec<u8>>>,
    }

    impl Write for &Monitor {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.bytes.borrow_mut().write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for &Monitor {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.bytes.borrow_mut().seek(pos)
        }
    }

    impl Output for &Monitor {
        fn layout(&self) -> Result<Layout> {
            Ok(self.mode.get())
        }

        fn active(&self) -> bool {
            self.active.get()
        }

        fn switch(&self, enable: bool) -> io::Result<()> {
            self.switches.borrow_mut().push(enable);
            Ok(())
        }
    }

    #[test]
    fn real_raster_and_virtual_output_restore_on_switch_and_mode_change() {
        let layout = Layout {
            width: 640,
            height: 480,
            format: Format::Bgr,
            pixel_bytes: 4,
            origin: 0,
            stride: 640 * 4,
        };
        let monitor = Monitor {
            active: Cell::new(true),
            mode: Cell::new(layout),
            switches: RefCell::default(),
            bytes: RefCell::default(),
        };
        let mut ui = Ui::default();
        let mut graphics = Graphics::new(&monitor).unwrap();
        graphics.draw(&ui).unwrap();
        let first = monitor.bytes.borrow().get_ref().clone();
        assert_eq!(first.len(), 640 * 480 * 4);
        assert!(first.as_chunks::<4>().0.iter().any(|p| p[0] != p[2]));
        ui.panel = Panel::Settings;
        graphics.draw(&ui).unwrap();
        let second = monitor.bytes.borrow().get_ref().clone();
        assert_ne!(first, second);
        monitor.active.set(false);
        monitor.bytes.borrow_mut().get_mut().fill(42);
        graphics.draw(&ui).unwrap();
        assert!(monitor.bytes.borrow().get_ref().iter().all(|&b| b == 42));
        monitor.active.set(true);
        graphics.draw(&ui).unwrap();
        assert_eq!(monitor.bytes.borrow().get_ref(), &second);
        monitor.mode.set(Layout {
            width: 800,
            ..layout
        });
        assert!(graphics.draw(&ui).is_err());
        drop(graphics);
        assert_eq!(*monitor.switches.borrow(), [true, true, false]);
        assert!(Graphics::new(tempfile::tempfile().unwrap()).is_err());
    }
}
