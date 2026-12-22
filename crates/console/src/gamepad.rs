use crate::controller::Mapping;
use evdev::{AttributeSetRef, Device, InputEvent, KeyCode};
use runfob_ui::Action;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

struct Pad {
    device: Device,
    mapping: Mapping,
}

impl Pad {
    fn open(path: &Path) -> Option<Self> {
        let device = Device::open(path).ok()?;
        let mapping = mapping(
            device.supported_keys()?,
            device.input_id().vendor(),
            device.name().unwrap_or_default(),
            device
                .get_absinfo()
                .into_iter()
                .flatten()
                .map(|(code, info)| (code.0, info.minimum(), info.maximum())),
        )?;
        device.set_nonblocking(true).ok()?;
        Some(Self { device, mapping })
    }

    fn poll(&mut self, actions: &mut Vec<Action>) -> bool {
        collect(&mut self.mapping, self.device.fetch_events(), actions)
    }
}

fn mapping(
    keys: &AttributeSetRef<KeyCode>,
    vendor: u16,
    name: &str,
    axes: impl IntoIterator<Item = (u16, i32, i32)>,
) -> Option<Mapping> {
    if !keys.contains(KeyCode::BTN_SOUTH) || keys.contains(KeyCode::KEY_ENTER) {
        return None;
    }
    let mut mapping = Mapping::new(vendor, name);
    for (code, min, max) in axes {
        mapping.calibrate(code, min, max);
    }
    Some(mapping)
}

fn collect(
    mapping: &mut Mapping,
    events: io::Result<impl Iterator<Item = InputEvent>>,
    actions: &mut Vec<Action>,
) -> bool {
    let events = match events {
        Ok(events) => events,
        Err(err) => {
            return matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            );
        }
    };
    let start = actions.len();
    let mut last = None;
    for ev in events {
        // A D-pad can emit button and hat-axis events in the same report.
        // Preserve independent presses batched into the same read.
        if ev.event_type().0 == 0 {
            last = None;
        } else if let Some(action) = mapping.event(ev.event_type().0, ev.code(), ev.value())
            && last != Some(action)
            && actions.len() - start < 16
        {
            actions.push(action);
            last = Some(action);
        }
    }
    true
}

/// Only controller nodes are granted to the service by udev. On disconnect
/// the whole per-device mapper drops, including any held analog directions.
#[derive(Default)]
pub struct Gamepads(BTreeMap<PathBuf, Pad>);

impl Gamepads {
    pub fn discover(&mut self, directory: &Path) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().as_encoded_bytes().starts_with(b"event") {
                continue;
            }
            let path = entry.path();
            if !self.0.contains_key(&path)
                && let Some(pad) = Pad::open(&path)
            {
                self.0.insert(path, pad);
            }
        }
    }

    pub fn poll(&mut self, actions: &mut Vec<Action>) -> bool {
        self.0.retain(|_, pad| pad.poll(actions));
        !self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use evdev::AttributeSet;

    #[test]
    fn controller_reports_preserve_separate_presses_and_reject_keyboards() {
        let mut keys = AttributeSet::new();
        assert!(mapping(&keys, 0, "", []).is_none());
        keys.insert(KeyCode::BTN_SOUTH);
        let mut pad = mapping(&keys, 0, "controller", [(0, -128, 128)]).unwrap();
        keys.insert(KeyCode::KEY_ENTER);
        assert!(mapping(&keys, 0, "", []).is_none());
        let mut actions = Vec::new();
        let batch = [
            InputEvent::new(1, 0x221, 1),
            InputEvent::new(3, 0x11, 1),
            InputEvent::new(0, 0, 0),
            InputEvent::new(3, 0x11, 1),
            InputEvent::new(3, 0, 127),
        ];
        assert!(collect(&mut pad, Ok(batch.into_iter()), &mut actions));
        assert_eq!(actions, [Action::Down, Action::Down, Action::Right]);
        let flood = batch.into_iter().cycle().take(200);
        assert!(collect(&mut pad, Ok(flood), &mut actions));
        assert_eq!(actions.len(), 3 + 16);
        for (error, keep) in [
            (io::ErrorKind::WouldBlock, true),
            (io::ErrorKind::Interrupted, true),
            (io::ErrorKind::UnexpectedEof, false),
        ] {
            let result = Err::<std::iter::Empty<InputEvent>, _>(io::Error::from(error));
            assert_eq!(collect(&mut pad, result, &mut actions), keep);
        }
    }

    #[test]
    fn unavailable_nodes_and_non_input_files_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let mut pads = Gamepads::default();
        pads.discover(&dir.path().join("unavailable"));
        for name in ["event0", "other"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        pads.discover(dir.path());
        assert!(!pads.poll(&mut Vec::new()));
    }
}
