use runfob_ui::Action;

/// Raw button and hat-axis events are converted to semantic actions at the
/// edge. Both keyboard and controller then use the same transitions.
fn controller(kind: u16, code: u16, value: i32) -> Option<Action> {
    use Action::*;
    // Linux UAPI input-event-codes.h. Filter button release (0) and repeat (2).
    match (kind, code, value) {
        (1, 0x130, 1) => Some(Enter),    // BTN_SOUTH
        (1, 0x131, 1) => Some(Back),     // BTN_EAST
        (1, 0x133, 1) => Some(Runs),     // BTN_NORTH
        (1, 0x134, 1) => Some(Chart),    // BTN_WEST
        (1, 0x136, 1) => Some(Worker),   // BTN_TL
        (1, 0x137, 1) => Some(Period),   // BTN_TR
        (1, 0x13a, 1) => Some(Order),    // BTN_SELECT
        (1, 0x13b, 1) => Some(Settings), // BTN_START
        (1, 0x220, 1) | (3, 0x11, -1) => Some(Up),
        (1, 0x221, 1) | (3, 0x11, 1) => Some(Down),
        (1, 0x222, 1) | (3, 0x10, -1) => Some(Left),
        (1, 0x223, 1) | (3, 0x10, 1) => Some(Right),
        _ => None,
    }
}

/// Keep a separate dead zone for releasing a stick. One tilt emits a single
/// action, even when a controller reports a stream of slightly different values.
#[derive(Default)]
struct Axis {
    min: i32,
    max: i32,
    held: i8,
}

impl Axis {
    fn edge(&mut self, value: i32) -> Option<i32> {
        let span = i64::from(self.max) - i64::from(self.min);
        if span <= 0 {
            return None;
        }
        let offset = i64::from(value) * 2 - i64::from(self.min) - i64::from(self.max);
        if offset.abs() * 100 <= span * 30 {
            self.held = 0;
        } else if offset.abs() * 100 >= span * 65 && i64::from(self.held) != offset.signum() {
            self.held = offset.signum() as i8;
            return Some(i32::from(self.held));
        }
        None
    }
}

pub struct Mapping {
    xbox: bool,
    stick: [Axis; 2],
}

impl Mapping {
    pub fn new(vendor: u16, name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        Self {
            xbox: vendor == 0x045e || name.contains("xbox") || name.contains("x-box"),
            stick: Default::default(),
        }
    }

    pub fn calibrate(&mut self, axis: u16, min: i32, max: i32) {
        if let Some(slot) = self.stick.get_mut(usize::from(axis)) {
            *slot = Axis { min, max, held: 0 };
        }
    }

    pub fn event(&mut self, kind: u16, code: u16, value: i32) -> Option<Action> {
        match (kind, code) {
            (3, 0 | 1) => {
                let edge = self.stick[usize::from(code)].edge(value)?;
                controller(3, 0x10 + code, edge)
            }
            // xpad sends BTN_X and BTN_Y, aliased by Linux to BTN_NORTH
            // and BTN_WEST even though their physical positions are reversed.
            (1, 0x133) if self.xbox => controller(kind, 0x134, value),
            (1, 0x134) if self.xbox => controller(kind, 0x133, value),
            _ => controller(kind, code, value),
        }
    }
}

#[cfg(test)]
mod tests;
