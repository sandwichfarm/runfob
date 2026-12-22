//! Supplement mount ancestry with early boot and hibernation identifiers.
//! A UEFI system partition need not stay mounted after startup.
use super::Block;
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, fs, path::Path};
use uuid::Uuid;

const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
const LOADER: &str = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";

#[derive(Default)]
pub(super) struct Boot {
    ids: BTreeSet<String>,
    names: BTreeSet<String>,
    labels: BTreeSet<String>,
}

impl Boot {
    pub(super) fn references(&self, volume: &Block) -> bool {
        self.names.contains(&volume.kname)
            || volume
                .label
                .as_ref()
                .is_some_and(|s| self.labels.contains(s))
            || [&volume.uuid, &volume.ptuuid, &volume.partuuid]
                .into_iter()
                .flatten()
                .any(|id| self.ids.contains(&id.to_ascii_lowercase()))
    }

    pub(super) fn load(variables: &Path, cmdline: &str) -> Result<Self> {
        let mut boot = Self::default();
        for name in ["LoaderDevicePartUUID", "StubDevicePartUUID"] {
            let path = variables.join(format!("{name}-{LOADER}"));
            if path.try_exists()? {
                let data = fs::read(path)?;
                let text = data
                    .get(4..)
                    .context("invalid loader partition identifier")?;
                let (words, tail) = text.as_chunks::<2>();
                ensure!(tail.is_empty(), "invalid loader partition encoding");
                let utf16 = words
                    .iter()
                    .map(|b| u16::from_le_bytes(*b))
                    .collect::<Vec<_>>();
                let string = String::from_utf16(&utf16)?;
                boot.ids
                    .insert(Uuid::parse_str(string.trim_end_matches('\0'))?.to_string());
            }
        }
        let current = variables.join(format!("BootCurrent-{GLOBAL}"));
        if current.try_exists()? {
            let data = fs::read(current)?;
            let id = u16::from_le_bytes(data.get(4..).context("invalid BootCurrent")?.try_into()?);
            // The variable name is generated exclusively from a u16. Never open
            // paths found in the firmware's description or kernel arguments.
            let entry = fs::read(variables.join(format!("Boot{id:04X}-{GLOBAL}")))?;
            boot.efi_option(&entry)?;
        }

        for arg in cmdline.split_ascii_whitespace() {
            let Some(("root" | "resume" | "live-media" | "bootdev", value)) = arg.split_once('=')
            else {
                continue;
            };
            let value = value.trim_matches('"');
            if let Some(id) = [
                "PARTUUID=",
                "UUID=",
                "/dev/disk/by-uuid/",
                "/dev/disk/by-partuuid/",
            ]
            .iter()
            .find_map(|s| value.strip_prefix(s))
            {
                let id = id.split_once("/PARTNROFF=").map_or(id, |p| p.0);
                boot.ids.insert(id.to_ascii_lowercase());
            } else if let Some(label) = value
                .strip_prefix("LABEL=")
                .or_else(|| value.strip_prefix("/dev/disk/by-label/"))
            {
                boot.labels
                    .insert(super::unescape(label).replace("\\x20", " "));
            } else if let Some(name) = value.strip_prefix("/dev/") {
                boot.names.insert(name.to_owned());
            }
        }
        Ok(boot)
    }

    // efivarfs prefixes four attribute bytes. EFI_LOAD_OPTION then contains
    // attributes, FilePathListLength, a NUL-terminated CHAR16 description and
    // bounded device-path nodes. UEFI 2.10 sections 3.1.3 and 10.3.5.1.
    fn efi_option(&mut self, data: &[u8]) -> Result<()> {
        let header = data.get(..10).context("truncated EFI load option")?;
        let path_len = u16::from_le_bytes([header[8], header[9]]) as usize;
        let description = data[10..].as_chunks::<2>().0;
        let end = description
            .iter()
            .position(|v| *v == [0, 0])
            .context("truncated EFI description")?;
        let start = 10 + 2 * (end + 1);
        let mut nodes = data
            .get(start..start + path_len)
            .context("truncated EFI device path")?;
        let mut usb = false;
        while !nodes.is_empty() {
            let [kind, sub, lo, hi] = *nodes
                .first_chunk::<4>()
                .context("truncated EFI path node")?;
            let size = u16::from_le_bytes([lo, hi]) as usize;
            ensure!(size >= 4 && size <= nodes.len(), "invalid EFI path length");
            let (node, remaining) = nodes.split_at(size);
            nodes = remaining;
            match (kind, sub) {
                (3, 5 | 15 | 16) => usb = true, // USB, USB class, USB WWID
                (4, 1) => {
                    ensure!(node.len() == 42, "invalid EFI hard drive path");
                    match node[41] {
                        1 => {
                            let mbr = u32::from_le_bytes(node[24..28].try_into()?);
                            self.ids.insert(format!("{mbr:08x}"));
                        }
                        2 => {
                            let guid = Uuid::from_bytes_le(node[24..40].try_into()?);
                            ensure!(!guid.is_nil(), "invalid boot partition GUID");
                            self.ids.insert(guid.to_string());
                        }
                        0 => (),
                        _ => anyhow::bail!("unknown boot partition signature"),
                    }
                }
                _ => (),
            }
        }
        ensure!(
            !usb || !self.ids.is_empty(),
            "firmware reports an unidentified USB boot device"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::Inventory;

    const PART: &str = "e1723437-db8f-4999-97f6-58f8ae949add";

    fn disk() -> Block {
        let json = include_bytes!("../../tests/fixtures/linux-usb.json");
        serde_json::from_slice::<Inventory>(json)
            .unwrap()
            .blockdevices
            .remove(0)
    }

    fn efi_entry(nodes: &[u8]) -> Vec<u8> {
        let mut entry = vec![0; 8];
        entry.extend_from_slice(&(nodes.len() as u16).to_le_bytes());
        entry.extend_from_slice(&[b'A', 0, 0, 0]);
        entry.extend_from_slice(nodes);
        entry.extend_from_slice(b"optional-data");
        entry
    }

    #[test]
    fn boot_sources_and_hibernation_devices_remain_protected_when_unmounted() {
        let vars = tempfile::tempdir().unwrap();
        let disk = disk();
        for arg in [
            "root=/dev/sdb1",
            "root=UUID=fa1f-4f01",
            "resume=/dev/disk/by-uuid/FA1F-4F01",
            "root=PARTUUID=e1723437-db8f-4999-97f6-58f8ae949add/PARTNROFF=1",
            r"live-media=LABEL=My\040USB",
            r"bootdev=/dev/disk/by-label/My\x20USB",
        ] {
            let boot = Boot::load(vars.path(), &format!("quiet {arg} loglevel=3")).unwrap();
            assert!(boot.references(&disk.children[0]), "{arg}");
            assert!(!boot.references(&disk));
        }
        let boot = Boot::load(vars.path(), "other=/dev/sdb1 root=/dev/vda1 resume=none").unwrap();
        assert!(!boot.references(&disk.children[0]));
        let variable = vars.path().join(format!("LoaderDevicePartUUID-{LOADER}"));
        let mut data = vec![0; 4];
        for word in format!("{PART}\0").encode_utf16() {
            data.extend_from_slice(&word.to_le_bytes());
        }
        fs::write(&variable, &data).unwrap();
        assert!(
            Boot::load(vars.path(), "")
                .unwrap()
                .references(&disk.children[0])
        );
        data.pop();
        fs::write(&variable, data).unwrap();
        assert!(Boot::load(vars.path(), "").is_err());
    }

    #[test]
    fn current_firmware_selection_matches_gpt_guid_or_mbr_disk_signature() {
        let vars = tempfile::tempdir().unwrap();
        fs::write(
            vars.path().join(format!("BootCurrent-{GLOBAL}")),
            [7, 0, 0, 0, 0xab, 0],
        )
        .unwrap();
        assert!(Boot::load(vars.path(), "").is_err());
        let option = vars.path().join(format!("Boot00AB-{GLOBAL}"));
        let mut hd = [0; 42];
        hd[..4].copy_from_slice(&[4, 1, 42, 0]);
        hd[24..40].copy_from_slice(&Uuid::parse_str(PART).unwrap().to_bytes_le());
        hd[41] = 2;
        let usb = [3, 5, 6, 0, 1, 0];
        let end = [127, 255, 4, 0];
        let write =
            |hd: &[u8]| fs::write(&option, efi_entry(&[&usb[..], hd, &end].concat())).unwrap();
        write(&hd);
        assert!(
            Boot::load(vars.path(), "")
                .unwrap()
                .references(&disk().children[0])
        );
        hd[41] = 1;
        hd[24..28].copy_from_slice(&0xcafebabe_u32.to_le_bytes());
        write(&hd);
        let mut mbr = disk();
        mbr.ptuuid = Some("cafebabe".into());
        assert!(Boot::load(vars.path(), "").unwrap().references(&mbr));
        hd[41] = 0;
        write(&hd);
        assert!(Boot::load(vars.path(), "").is_err());
        hd[41] = 3;
        write(&hd);
        assert!(Boot::load(vars.path(), "").is_err());
    }

    #[test]
    fn malformed_firmware_records_are_rejected_without_using_a_path_from_data() {
        for data in [
            vec![],
            vec![0; 10],
            vec![0xff; 40],
            efi_entry(&[1]),
            efi_entry(&[1, 1, 0, 0]),
            efi_entry(&[4, 1, 4, 0]),
            efi_entry(&[4, 1, 42, 0]),
            efi_entry(&[3, 5, 6, 0, 0, 0]),
        ] {
            assert!(Boot::default().efi_option(&data).is_err());
        }
    }
}
