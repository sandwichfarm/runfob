//! Synthetic inventory, IOCTL replies, lock guards and read-only pipe messages.
use super::*;
use serde_json::{Value, json};
use std::cell::RefCell;

const FIXTURE: &str = include_str!("inventory.json");

fn sample() -> Inventory {
    serde_json::from_str(FIXTURE).unwrap()
}

fn one(snapshot: Inventory) -> Candidate {
    let [device] = snapshot.candidates().unwrap().try_into().unwrap();
    device
}

fn frame(value: impl Serialize) -> Vec<u8> {
    let payload = serde_json::to_vec(&value).unwrap();
    let mut bytes = (payload.len() as u32).to_le_bytes().to_vec();
    bytes.extend(payload);
    bytes
}

#[test]
fn location_lookup_requires_one_unambiguous_usb_port() {
    let route = "PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(3)";
    let parse = |s: &str| usb_location(&s.encode_utf16().collect::<Vec<_>>());
    assert_eq!(
        parse(&format!("ACPI(USB)\0{route}\0\0")).as_deref(),
        Some(route)
    );
    let multi = format!("{route}#USBMI(0)");
    assert_eq!(parse(&format!("{multi}\0\0")), Some(multi));
    assert!(parse(&format!("{route}\0{route}#USB(1)\0\0")).is_none());
    assert!(parse(&format!("{route}\0")).is_none());
    assert!(parse(&format!("{route}#USBMI(\0\0")).is_none());
    assert!(parse(&format!("{route}#USBMI(foo)\0\0")).is_none());
    assert!(parse("ACPI(USB)\0\0").is_none());
    assert!(parse("PCIROOT(0)#USB(0)\0\0").is_none());
    assert!(parse("PCIROOT(0)#USB(P)\0\0").is_none());
    assert!(parse("\0\0").is_none());
    assert!(usb_location(&[0xdc00, 0, 0]).is_none());
}

fn inspector(calls: &mut usize) -> impl FnMut(&[String]) -> Result<Vec<Device>> {
    move |roots| {
        *calls += 1;
        let mut current = sample();
        current.excluded_roots = roots.to_vec();
        Ok(current
            .candidates()?
            .into_iter()
            .map(|d| d.device)
            .collect())
    }
}

#[test]
fn inventory_session_rechecks_new_exclusions_without_stale_results() {
    let snapshot = sample();
    let boot = &snapshot.excluded_roots;
    let mut with_sources = boot.clone();
    with_sources.push(snapshot.volumes[2].root.clone());
    let device = one(sample()).device;
    let mut requests = Vec::new();
    let selected = probe::request(boot, &mut requests, &mut frame([&device]).as_slice()).unwrap();
    assert_eq!(selected, [device]);
    let empty = frame(json!([]));
    assert!(
        probe::request(&with_sources, &mut requests, &mut empty.as_slice())
            .unwrap()
            .is_empty()
    );
    let mut replies = Vec::new();
    let mut calls = 0;
    probe::serve(
        &mut requests.as_slice(),
        &mut replies,
        inspector(&mut calls),
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(replies, [frame(selected), empty].concat());
}

#[test]
fn inventory_protocol_rejects_malformed_roots_and_never_treats_data_as_paths() {
    let root = sample().excluded_roots.remove(0);
    for invalid in [
        vec![],
        vec![root.clone(), root.replace("abc", "ABC")],
        vec![r"\\.\PhysicalDrive2".into()],
        vec![root.clone(); 129],
    ] {
        let mut sent = Vec::new();
        assert!(probe::request(&invalid, &mut sent, &mut &[][..]).is_err());
        assert!(sent.is_empty());
        let mut calls = 0;
        assert!(
            probe::serve(
                &mut frame(invalid).as_slice(),
                &mut sent,
                inspector(&mut calls)
            )
            .is_err()
        );
        assert_eq!(calls, 0);
        assert!(sent.is_empty());
    }
}

#[test]
fn inventory_protocol_rejects_truncation_oversize_or_unexpected_outcomes() {
    let roots = sample().excluded_roots;
    let valid = frame(&roots);
    let wrong_device = Device {
        serial: String::new(),
        ..one(sample()).device
    };
    for invalid in [
        vec![1],
        vec![0; 4],
        u32::MAX.to_le_bytes().to_vec(),
        valid[..valid.len() - 1].to_vec(),
        frame(json!({"write": "forbidden"})),
        frame([wrong_device]),
    ] {
        assert!(probe::request(&roots, &mut Vec::new(), &mut invalid.as_slice()).is_err());
        let mut calls = 0;
        assert!(
            probe::serve(
                &mut invalid.as_slice(),
                &mut Vec::new(),
                inspector(&mut calls)
            )
            .is_err()
        );
        assert_eq!(calls, 0);
    }
    assert!(probe::request(&roots, &mut Vec::new(), &mut &[][..]).is_err());
    let mut sent = Vec::new();
    assert!(
        probe::serve(&mut valid.as_slice(), &mut sent, |_| {
            anyhow::bail!("inventory unsupported")
        })
        .is_err()
    );
    assert!(sent.is_empty());
}

#[test]
fn inventory_binds_the_whole_disk_and_unlettered_volumes() {
    let expected = one(sample());
    assert_eq!(expected.number, 2);
    assert_eq!(expected.device.bytes, 8 << 30);
    assert_eq!(expected.device.serial, "LABX1234");
    assert_eq!(expected.device.model, "Example Lab USB");
    assert_eq!(expected.volumes.len(), 2);
    assert_eq!(
        expected.device.volumes,
        [r"C:\mounts\usb\", r"E:\", &expected.volumes[1].root]
    );
    assert_eq!(expected.device.confirmation(), "ERASE 1234");
    assert!(crate::validate_device(&expected.device).is_ok());

    let mut reordered = sample();
    reordered.volumes[1].mounts.reverse();
    reordered.volumes.reverse();
    reordered.partitions[0]
        .access_paths
        .as_mut()
        .unwrap()
        .reverse();
    reordered.partitions.reverse();
    assert_eq!(expected.device, one(reordered).device);

    let mut moved = sample();
    moved.disks[0].location = Some("PCIROOT(0)#USBROOT(1)#USB(2)".into());
    assert_ne!(expected.device.id, one(moved).device.id);

    let mut replaced = sample();
    replaced.disks[0].unique_id = Some("different hardware".into());
    assert_ne!(expected.device.id, one(replaced).device.id);

    let mut repartitioned = sample();
    repartitioned.partitions[1].guid = Some("{58edbe8a-17fd-49ef-a82f-173f599fd786}".into());
    assert_ne!(expected.device.id, one(repartitioned).device.id);
}

#[test]
fn selection_is_invalidated_by_replacement_or_a_new_confirmation_collision() {
    let wanted = one(sample()).device;
    assert_eq!(
        select(sample().candidates().unwrap(), &wanted)
            .unwrap()
            .device,
        wanted
    );
    let mut replacement = one(sample());
    replacement.device.id.push('x');
    assert!(select(vec![replacement], &wanted).is_err());
    let mut second = one(sample());
    second.device.id = "win-other".into();
    second.device.serial = "ANOTHER1234".into();
    assert!(select(vec![one(sample()), second], &wanted).is_err());
}

#[test]
fn blank_usb_and_non_windows_partitions_need_no_drive_letter() {
    let mut blank = sample();
    blank.disks[0].partition_style = 0;
    blank.disks[0].number_of_partitions = 0;
    blank.disks[0].guid = None;
    blank.partitions.clear();
    blank.volumes.truncate(1);
    assert!(one(blank).volumes.is_empty());

    let mut unrecognized = sample();
    unrecognized.partitions[1].access_paths = None;
    unrecognized.volumes.pop();
    assert_eq!(one(unrecognized).volumes.len(), 1);
}

#[test]
fn missing_required_wmi_evidence_rejects_inventory() {
    for (collection, field) in [
        ("disks", "IsBoot"),
        ("disks", "IsSystem"),
        ("disks", "BusType"),
        ("disks", "NumberOfPartitions"),
        ("disks", "IsReadOnly"),
        ("partitions", "IsOffline"),
        ("partitions", "Offset"),
        ("partitions", "IsShadowCopy"),
    ] {
        let mut raw: Value = serde_json::from_str(FIXTURE).unwrap();
        raw[collection][0].as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<Inventory>(raw).is_err(), "{field}");
    }
}

#[test]
fn inaccessible_unsafe_and_ambiguous_disks_are_omitted() {
    let cases = [
        ("Number", json!(u32::MAX)),
        ("Path", json!(r"\\.\PhysicalDrive2")),
        ("Location", Value::Null),
        ("FriendlyName", json!("  ")),
        ("UniqueId", Value::Null),
        ("SerialNumber", Value::Null),
        ("SerialNumber", json!("LAB\u{1b}1234")),
        ("SerialNumber", json!("LÄB1234")),
        ("Size", json!(0)),
        ("Size", json!(8589934593_u64)),
        ("BusType", json!(11)), // SATA
        ("BusType", json!(14)), // Virtual
        ("BusType", json!(15)), // File-backed virtual
        ("BusType", json!(16)), // Storage Spaces
        ("BusType", json!(17)), // NVMe
        ("LogicalSectorSize", json!(4096)),
        ("PhysicalSectorSize", json!(0)),
        ("PartitionStyle", json!(0)),
        ("PartitionStyle", json!(3)),
        ("NumberOfPartitions", json!(1)),
        ("IsBoot", json!(true)),
        ("BootFromDisk", json!(true)),
        ("IsSystem", json!(true)),
        ("IsReadOnly", json!(true)),
        ("IsOffline", json!(true)),
        ("IsClustered", json!(true)),
        ("HealthStatus", json!(1)),
    ];
    for (field, value) in cases {
        let mut inventory = sample();
        let mut disk = serde_json::to_value(&inventory.disks[0]).unwrap();
        disk[field] = value;
        inventory.disks[0] = serde_json::from_value(disk).unwrap();
        assert!(inventory.candidates().unwrap().is_empty(), "{field}");
    }
    let mut duplicates = sample();
    let mut other = duplicates.disks[0].clone();
    other.number = 3;
    other.path.push_str("-other");
    other.unique_id = Some("different".into());
    other.serial_number = Some("labx1234".into());
    duplicates.disks.push(other);
    assert!(duplicates.candidates().unwrap().is_empty());

    let mut duplicated_id = sample();
    let mut other = duplicated_id.disks[0].clone();
    other.number = 5;
    other.path.push_str("-duplicate");
    other.serial_number = Some("DIFFERENT".into());
    duplicated_id.disks.push(other);
    assert!(duplicated_id.candidates().unwrap().is_empty());
}

#[test]
fn unsafe_overlapping_and_overflowing_partitions_are_rejected() {
    for (field, value) in [
        ("PartitionNumber", json!(0)),
        ("PartitionNumber", json!(1)),
        ("Offset", json!(1 << 20)),
        ("Offset", json!(u64::MAX)),
        ("Offset", json!(4294967297_u64)),
        ("Size", json!(0)),
        ("Size", json!(513)),
        ("Size", json!(8589934592_u64)),
        ("AccessPaths", json!([r"F:\"])),
        ("IsBoot", json!(true)),
        ("IsSystem", json!(true)),
        ("IsReadOnly", json!(true)),
        ("IsOffline", json!(true)),
        ("IsShadowCopy", json!(true)),
    ] {
        let mut inventory = sample();
        let mut part = serde_json::to_value(&inventory.partitions[1]).unwrap();
        part[field] = value;
        inventory.partitions[1] = serde_json::from_value(part).unwrap();
        assert!(inventory.candidates().unwrap().is_empty(), "{field}");
    }
}

#[test]
fn protected_and_spanned_volumes_cannot_be_targets() {
    let mut protected = sample();
    protected
        .excluded_roots
        .push(protected.volumes[2].root.to_ascii_uppercase());
    assert!(protected.candidates().unwrap().is_empty());
    let mut spanned = sample();
    let extra = spanned.volumes[0].extents[0].clone();
    spanned.volumes[1].extents.push(extra);
    assert!(spanned.candidates().unwrap().is_empty());
    let mut inconsistent = sample();
    inconsistent.volumes[2].extents[0].length -= 512;
    assert!(inconsistent.candidates().unwrap().is_empty());
    let mut absent = sample();
    absent.volumes.pop();
    assert!(absent.candidates().unwrap().is_empty());
}

#[test]
fn missing_or_invalid_volume_evidence_stops_discovery() {
    for root in [
        r"E:\",
        r"\\.\PhysicalDrive1",
        r"\\?\Volume{12345678-9abc-4def-8abc-000000000001}\..\",
        r"\\?\Volume{12345678X9abc-4def-8abc-000000000001}\",
        r"\\?\Volume{zzzzzzzz-9abc-4def-8abc-000000000001}\",
    ] {
        assert!(!is_volume_root(root));
    }
    let mut absent = sample();
    absent.volumes.remove(0);
    assert!(absent.candidates().is_err());
    let mut duplicate = sample();
    duplicate.volumes.push(duplicate.volumes[1].clone());
    assert!(duplicate.candidates().is_err());
    let mut empty = sample();
    empty.volumes[1].extents.clear();
    assert!(empty.candidates().is_err());
    let mut conflicting = sample();
    conflicting.volumes[2].mounts.push(r"e:\".into());
    assert!(conflicting.candidates().is_err());
    let mut unknown_boot = sample();
    unknown_boot.excluded_roots.clear();
    assert!(unknown_boot.candidates().is_err());
}

#[test]
fn volume_extents_use_aligned_c_layout_and_signed_offsets() {
    let mut packet = [0; 56];
    packet[..4].copy_from_slice(&2_u32.to_le_bytes());
    for (i, start) in [(8, 1024_u64), (32, 2048)] {
        packet[i] = 2;
        packet[i + 8..i + 16].copy_from_slice(&start.to_le_bytes());
        packet[i + 16..i + 24].copy_from_slice(&512_u64.to_le_bytes());
    }
    assert_eq!(
        extents(&packet).unwrap(),
        [
            Extent {
                disk: 2,
                start: 1024,
                length: 512
            },
            Extent {
                disk: 2,
                start: 2048,
                length: 512
            }
        ]
    );
    for length in 0..packet.len() {
        assert!(extents(&packet[..length]).is_err());
    }
    for (offset, byte) in [(0, 0), (0, 255), (23, 128), (25, 0), (31, 128)] {
        let mut corrupt = packet;
        corrupt[offset] = byte;
        assert!(extents(&corrupt).is_err());
    }
    packet[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(extents(&packet).is_err());
}

#[test]
fn open_handle_must_prove_the_exact_selected_hardware() {
    let candidate = one(sample());
    let mut number = [0; 12];
    number[0] = 7;
    number[4] = 2;
    let length = candidate.device.bytes.to_le_bytes();
    let mut alignment = [0; 28];
    alignment[0] = 28;
    alignment[4] = 28;
    alignment[16..20].copy_from_slice(&512_u32.to_le_bytes());
    alignment[20..24].copy_from_slice(&4096_u32.to_le_bytes());
    let mut descriptor = [0; 50];
    descriptor[0] = 40;
    descriptor[4] = 50;
    descriptor[24] = 40;
    descriptor[28] = 7;
    descriptor[40..].copy_from_slice(b"labx1234 \0");

    let valid = [number.as_slice(), &length, &alignment, &descriptor];
    let verify = |fields: [&[u8]; 4]| {
        validate_handle(&candidate, fields[0], fields[1], fields[2], fields[3])
    };
    verify(valid).unwrap();
    for field in 0..valid.len() {
        let mut short = valid;
        short[field] = &valid[field][..3];
        assert!(verify(short).is_err());
    }
    for (index, offset, byte) in [
        (0, 0, 1),
        (0, 4, 3),
        (0, 8, 1),
        (1, 0, 1),
        (2, 0, 0),
        (2, 4, 20),
        (2, 17, 16),
        (2, 21, 2),
        (3, 0, 0),
        (3, 4, 255),
        (3, 24, 0),
        (3, 24, 255),
        (3, 28, 17),
        (3, 40, b'X'),
        (3, 40, 255),
        (3, 49, b'X'),
    ] {
        let mut fields = valid;
        let mut modified = valid[index].to_vec();
        modified[offset] = byte;
        fields[index] = &modified;
        assert!(verify(fields).is_err(), "{index} at {offset}");
    }
}

#[test]
fn lock_all_then_revalidate_then_dismount_then_write_and_release() {
    struct Lock<'a>(&'a RefCell<Vec<&'static str>>);
    impl Drop for Lock<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push("release");
        }
    }
    let selected = one(sample());
    let steps = ["lock", "lock", "verify", "dismount", "dismount", "write"];
    for fail_at in 0..=steps.len() {
        let events = RefCell::new(Vec::new());
        let record = |name| -> Result<()> {
            let mut events = events.borrow_mut();
            events.push(name);
            ensure!(events.len() != fail_at + 1, "simulated failure");
            Ok(())
        };
        let result = with_volume_locks(
            &selected.volumes,
            |_| {
                record("lock")?;
                Ok(Lock(&events))
            },
            |locks| {
                assert_eq!(locks.len(), 2);
                record("verify")
            },
            |_| record("dismount"),
            || record("write"),
        );
        assert_eq!(result.is_ok(), fail_at == steps.len());
        let mut expected = steps[..(fail_at + 1).min(steps.len())].to_vec();
        expected.extend(std::iter::repeat_n("release", fail_at.min(2)));
        assert_eq!(events.into_inner(), expected);
    }
}
