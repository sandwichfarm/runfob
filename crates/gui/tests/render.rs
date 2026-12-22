//! Framebuffer contract and regression checks, independent of display hardware.

#[path = "../examples/support/mod.rs"]
mod support;

use runfob_gui::Renderer;
use runfob_ui::{Action::*, Panel};

fn at(frame: &[u8], stride: usize, x: usize, y: usize) -> [u8; 4] {
    frame.as_chunks::<4>().0[y * stride + x]
}

#[test]
fn rejects_empty_too_small_and_oversized_displays_before_allocating() {
    for (w, h) in [
        (0, 0),
        (639, 480),
        (640, 479),
        (7680, 4320),
        (u32::MAX, u32::MAX),
    ] {
        assert!(Renderer::new(w, h).is_err());
    }
}

#[test]
fn pixels_include_the_cutout_mark_terminals_chart_and_visible_focus() {
    let mut r = Renderer::new(1190, 685).unwrap();
    let mut ui = support::sample();
    let frame = r.render(&ui);
    let focus = [0xff, 0x99, 0x6e, 255];
    let graphite = [0x1e, 0x1e, 0x1c, 255];
    assert_eq!(at(frame, 1190, 45, 39), [0xef, 0x4c, 0x24, 255]);
    assert_eq!(at(frame, 1190, 46, 30), graphite);
    assert_eq!(at(frame, 1190, 54, 34), graphite);
    assert_eq!(at(frame, 1190, 545, 75), [0xf6, 0x65, 0x39, 255]);
    assert_eq!(at(frame, 1190, 0, 378), focus);
    assert_eq!(at(frame, 1190, 678, 378), [0xff, 0x79, 0x50, 255]);
    assert_eq!(at(frame, 1190, 678, 454), [0xff, 0x79, 0x50, 255]);
    assert_eq!(at(frame, 1190, 678, 530), [0x49, 0x49, 0x41, 255]);
    assert_eq!(at(frame, 1190, 323, 193), [0xf3, 0xbe, 0x6d, 255]);
    assert_eq!(at(frame, 1190, 955, 183), [0xa7, 0xb7, 0xf9, 255]);
    ui.handle(Down);
    let frame = r.render(&ui);
    assert_ne!(at(frame, 1190, 0, 378), focus);
    assert_eq!(at(frame, 1190, 0, 454), focus);
    ui.handle(Enter);
    let frame = r.render(&ui);
    assert_eq!(at(frame, 1190, 1170, 160), [0x23, 0x23, 0x20, 255]);
    assert_ne!(at(frame, 1190, 46, 30), graphite);
}

#[test]
fn frame_is_fully_opaque_and_packed_at_common_resolutions() {
    let ui = support::sample();
    for (w, h) in [
        (640, 480),
        (800, 600),
        (1024, 768),
        (1280, 720),
        (1366, 768),
        (1920, 1080),
        (3840, 2160),
        (2560, 1080),
        (768, 1024),
    ] {
        let mut r = Renderer::new(w, h).unwrap();
        let pixels = r.render(&ui);
        assert_eq!(pixels.len(), (w * h * 4) as usize);
        assert!(
            pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
            "alpha at {w}x{h}"
        );
        assert!(pixels.as_chunks::<4>().0.contains(&[0xef, 0x4c, 0x24, 255]));
        assert!(pixels.as_chunks::<4>().0.contains(&[0xff, 0x99, 0x6e, 255]));
        let ptr = pixels.as_ptr();
        assert_eq!(r.render(&ui).as_ptr(), ptr);
    }
}

#[test]
fn warm_and_cold_renderers_agree_after_navigation_and_overlay_changes() {
    let mut r = Renderer::new(800, 600).unwrap();
    let mut ui = support::sample();
    r.render(&ui);
    for action in [
        Down, Enter, Right, Back, Settings, Down, Back, Runs, Down, Enter, Up, Right, Chart, Back,
        PageDown, Back, Host, Enter, Back, Shutdown, Left, Back,
    ] {
        ui.handle(action);
        let mut cold = Renderer::new(800, 600).unwrap();
        let frame = r.render(&ui);
        assert!(frame == cold.render(&ui), "stale pixels after {action:?}");
    }
    ui.panel = Panel::Save;
    let empty = r.render(&ui).to_vec();
    ui.mask_len = 8;
    let masked = r.render(&ui);
    assert!(masked != empty);
    assert!(masked.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
}

#[test]
fn sampling_refreshes_only_the_expected_rows() {
    let mut ui = support::sample();
    let mut r = Renderer::new(1190, 685).unwrap();
    let old = r.render(&ui).to_vec();
    ui.snapshot.workers[1].elapsed_secs += 1;
    let frame = r.render(&ui);
    assert!(frame != old);
    let first = 416 * 1190 * 4;
    let last = 492 * 1190 * 4;
    assert!(frame[..first] == old[..first]);
    assert!(frame[last..] == old[last..]);
    ui.snapshot.system.samples.truncate(1);
    ui.snapshot.system.memory_pressure = true;
    ui.snapshot.workers.pop();
    ui.snapshot.settings.compact = true;
    let mut cold = Renderer::new(1190, 685).unwrap();
    assert!(r.render(&ui) == cold.render(&ui));
}
