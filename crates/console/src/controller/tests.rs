use super::*;

#[test]
fn controller_maps_physical_buttons_and_hat_axes_without_repeat_or_release() {
    use Action::*;
    for (code, action) in [
        (0x130, Enter),
        (0x131, Back),
        (0x133, Runs),
        (0x134, Chart),
        (0x136, Worker),
        (0x137, Period),
        (0x13a, Order),
        (0x13b, Settings),
        (0x220, Up),
        (0x221, Down),
        (0x222, Left),
        (0x223, Right),
    ] {
        assert_eq!(controller(1, code, 1), Some(action));
        assert_eq!(controller(1, code, 0), None);
        assert_eq!(controller(1, code, 2), None);
    }
    for (axis, value, action) in [
        (0x10, -1, Left),
        (0x10, 1, Right),
        (0x11, -1, Up),
        (0x11, 1, Down),
    ] {
        assert_eq!(controller(3, axis, value), Some(action));
        assert_eq!(controller(3, axis, 0), None);
    }
    assert_eq!(controller(1, 0x30, 1), None);
}

#[test]
fn xbox_aliases_and_generic_button_positions_reach_the_same_actions() {
    let mut pad = Mapping::new(0, "Generic");
    assert_eq!(pad.event(1, 0x133, 1), Some(Action::Runs));
    assert_eq!(pad.event(1, 0x134, 1), Some(Action::Chart));
    for (vendor, name) in [
        (0x045e, "Gamepad"),
        (0, "Wired Xbox Controller"),
        (0, "x-box"),
    ] {
        let mut pad = Mapping::new(vendor, name);
        assert_eq!(pad.event(1, 0x133, 1), Some(Action::Chart));
        assert_eq!(pad.event(1, 0x134, 1), Some(Action::Runs));
        assert_eq!(pad.event(1, 0x133, 0), None);
    }
}

#[test]
fn signed_unsigned_and_uncalibrated_sticks_tolerate_jitter() {
    let mut mapping = Mapping::new(0, "Gamepad");
    assert_eq!(mapping.event(3, 0, i32::MAX), None);
    mapping.calibrate(0, -32768, 32767);
    mapping.calibrate(1, 0, 255);
    mapping.calibrate(2, 0, 255);
    assert_eq!(mapping.event(3, 0, -29000), Some(Action::Left));
    for x in [-28000, -16500, -31000] {
        assert_eq!(mapping.event(3, 0, x), None);
    }
    assert_eq!(mapping.event(3, 0, 100), None);
    assert_eq!(mapping.event(3, 0, -32000), Some(Action::Left));
    assert_eq!(mapping.event(3, 0, 29000), Some(Action::Right));
    assert_eq!(mapping.event(3, 1, 128), None);
    assert_eq!(mapping.event(3, 1, 2), Some(Action::Up));
    assert_eq!(mapping.event(3, 1, 255), Some(Action::Down));
    assert_eq!(mapping.event(3, 2, 255), None);
}
