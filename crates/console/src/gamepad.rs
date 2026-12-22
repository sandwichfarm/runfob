use crate::controller::Mapping;
#[cfg(not(test))]
use evdev::Device;
use evdev::{AttributeSetRef, InputEvent, KeyCode};
use runfob_ui::Action;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(test)]
use tests::Device;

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
    use evdev::{AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, InputId};

    // Only the device boundary is synthetic. The driver-facing map, input
    // decoder, discovery and connection lifecycle all run unchanged.
    pub(super) struct Device {
        keys: AttributeSet<KeyCode>,
        pending: bool,
        path: PathBuf,
    }

    impl Device {
        pub(super) fn open(path: &Path) -> io::Result<Self> {
            if !path.is_file() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let mut keys = AttributeSet::new();
            match std::fs::read(path)?.as_slice() {
                b"gamepad" => {}
                b"keyboard" => keys.insert(KeyCode::KEY_ENTER),
                _ => return Err(io::ErrorKind::InvalidInput.into()),
            }
            keys.insert(KeyCode::BTN_SOUTH);
            keys.insert(KeyCode::BTN_START);
            Ok(Self {
                keys,
                pending: true,
                path: path.into(),
            })
        }
        pub(super) fn supported_keys(&self) -> Option<&AttributeSetRef<KeyCode>> {
            Some(&self.keys)
        }
        pub(super) fn input_id(&self) -> InputId {
            InputId::new(BusType::BUS_VIRTUAL, 1, 1, 1)
        }
        pub(super) fn name(&self) -> Option<&str> {
            Some("Virtual gamepad")
        }
        pub(super) fn get_absinfo(
            &self,
        ) -> io::Result<impl Iterator<Item = (AbsoluteAxisCode, AbsInfo)>> {
            Ok(std::iter::once((
                AbsoluteAxisCode::ABS_X,
                AbsInfo::new(0, -128, 127, 0, 0, 0),
            )))
        }
        pub(super) fn set_nonblocking(&self, enabled: bool) -> io::Result<()> {
            assert!(enabled);
            Ok(())
        }
        pub(super) fn fetch_events(&mut self) -> io::Result<impl Iterator<Item = InputEvent>> {
            if !self.path.exists() {
                return Err(io::ErrorKind::NotFound.into());
            }
            if !std::mem::take(&mut self.pending) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            Ok([
                InputEvent::new(1, KeyCode::BTN_START.0, 1),
                InputEvent::new(1, KeyCode::BTN_START.0, 0),
                InputEvent::new(0, 0, 0),
            ]
            .into_iter())
        }
    }

    #[test]
    fn gamepads_are_discovered_only_once_and_removed_on_unplug() {
        let dir = tempfile::tempdir().unwrap();
        let event = dir.path().join("event2");
        std::fs::write(dir.path().join("event1"), b"keyboard").unwrap();
        std::fs::write(&event, b"gamepad").unwrap();
        let mut pads = Gamepads::default();
        let mut actions = Vec::new();
        for _ in 0..2 {
            pads.discover(dir.path());
            assert!(pads.poll(&mut actions));
        }
        assert_eq!(actions, [Action::Settings]);
        std::fs::remove_file(event).unwrap();
        assert!(!pads.poll(&mut actions));
    }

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
        std::fs::create_dir(dir.path().join("event-directory")).unwrap();
        for name in ["event0", "other"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        pads.discover(dir.path());
        assert!(!pads.poll(&mut Vec::new()));
    }
}
