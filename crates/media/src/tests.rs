use super::*;
use gpt::{
    GptConfig,
    partition_types::{EFI, LINUX_FS},
};
use runfob_release::fixtures;
use std::{
    io::{self, Cursor, Seek, SeekFrom, Write},
    sync::LazyLock,
};
use tempfile::{NamedTempFile, TempDir, tempfile};

static VAULT: LazyLock<Vec<u8>> = LazyLock::new(runfob_vault::fixtures::image);

fn plain_image<'a>(
    release: &'a Release,
    dir: &'a TempDir,
    delivery: Delivery,
) -> Result<(Image<'a>, u64)> {
    let image = Image {
        release,
        dir: dir.path(),
        vault: &VAULT,
        tools: &[],
        delivery,
    };
    Ok((image, minimum_bytes(release, &[], delivery)?))
}

fn bytes_at(reader: &mut (impl Read + Seek), offset: u64, length: usize) -> Vec<u8> {
    let mut buffer = vec![0; length];
    reader.seek(SeekFrom::Start(offset)).unwrap();
    reader.read_exact(&mut buffer).unwrap();
    buffer
}

fn target(capacity: u64) -> File {
    let file = tempfile().unwrap();
    file.set_len(capacity).unwrap();
    file
}

fn stage(data: impl Fn(&str) -> Vec<u8>) -> (Release, TempDir) {
    let release = fixtures::release_with(&data);
    let dir = TempDir::new().unwrap();
    for component in &release.manifest.components {
        fs::write(dir.path().join(&component.filename), data(&component.id)).unwrap();
    }
    (release, dir)
}

fn tiny(id: &str) -> Vec<u8> {
    id.as_bytes().to_vec()
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn le64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

// Check both tables independently of the GPT writer, including their CRCs.
fn inspect_gpt(disk: &mut (impl Read + Seek), capacity: u64) {
    let last = capacity / SECTOR - 1;
    let mbr = bytes_at(disk, 0, 512);
    assert_eq!(&mbr[510..], &[0x55, 0xaa]);
    assert_eq!(mbr[450], 0xee);
    assert_eq!(le32(&mbr, 454), 1);
    assert_eq!(le32(&mbr, 458), u32::try_from(last).unwrap_or(u32::MAX));

    let mut maps = vec![];
    for (this, other, entries) in [(1, last, 2), (last, 1, last - 32)] {
        let mut header = bytes_at(disk, this * SECTOR, 512);
        assert_eq!(&header[..8], b"EFI PART");
        assert_eq!(le32(&header, 12), 92);
        assert_eq!(le64(&header, 24), this);
        assert_eq!(le64(&header, 32), other);
        assert_eq!(le64(&header, 40), 34);
        assert_eq!(le64(&header, 48), last - 33);
        assert_eq!(le64(&header, 72), entries);
        assert_eq!(le32(&header, 80), 128);
        assert_eq!(le32(&header, 84), 128);
        let checksum = le32(&header, 16);
        header[16..20].fill(0);
        assert_eq!(crc32fast::hash(&header[..92]), checksum);
        let map = bytes_at(disk, entries * SECTOR, 128 * 128);
        assert_eq!(crc32fast::hash(&map), le32(&header, 88));
        maps.push((header[56..72].to_vec(), map));
    }
    assert_eq!(maps[0], maps[1]);
}

#[test]
fn plans_every_selection_in_canonical_order() {
    let release = fixtures::release(b"one sector or less");
    for mask in 0..(1 << TOOLS.len()) {
        let mut tools: Vec<String> = TOOLS
            .iter()
            .enumerate()
            .filter(|(index, _)| mask & (1 << index) != 0)
            .map(|(_, tool)| tool.to_string())
            .collect();
        let labels: Vec<_> = tools
            .iter()
            .map(|tool| format!("RUNFOB_{}", tool.to_ascii_uppercase()))
            .collect();
        tools.reverse();
        let preload = extents(&release, &tools, Delivery::Preload).unwrap();
        let download = extents(&release, &tools, Delivery::Download).unwrap();
        assert_eq!(
            minimum_bytes(&release, &tools, Delivery::Preload).unwrap(),
            (22 + tools.len() as u64) * MIB
        );
        assert_eq!(
            minimum_bytes(&release, &tools, Delivery::Download).unwrap(),
            21 * MIB
        );
        assert_eq!(download.len(), 4);
        assert_eq!(download, &preload[..4]);
        assert_eq!(preload[4].name, "RUNFOB_WORKER");
        assert!(preload[5..].iter().map(|p| &p.name).eq(&labels));
    }
}

#[test]
fn preload_round_trip_checks_each_region_and_leaves_gaps_alone() -> Result<()> {
    fn payload(id: &str) -> Vec<u8> {
        match id {
            "efi" => vec![23; MIB as usize],
            "host" => vec![47; MIB as usize + 17],
            _ => tiny(id),
        }
    }

    let (release, dir) = stage(payload);
    let tools = ["native", "rust", "python", "node"].map(String::from);
    let capacity = minimum_bytes(&release, &tools, Delivery::Preload)? + 7 * MIB + 3 * SECTOR;
    let mut disk = target(capacity);
    let gaps = [34 * SECTOR, MIB - 1, 26 * MIB, capacity - 33 * SECTOR - 1];
    for offset in gaps {
        disk.seek(SeekFrom::Start(offset))?;
        disk.write_all(&[0x5a])?;
    }
    // Old bytes in the last, partial block of the root must be cleared.
    disk.seek(SeekFrom::Start(4 * MIB - 1))?;
    disk.write_all(&[0xff])?;

    let image = Image {
        release: &release,
        dir: dir.path(),
        vault: &VAULT,
        tools: &tools,
        delivery: Delivery::Preload,
    };
    let mut transitions = Vec::new();
    let mut previous = (0, 0);
    image.write(&mut disk, capacity, |phase, done, total| {
        if done == 0 {
            assert_eq!(previous.0, previous.1);
            transitions.push(phase.to_owned());
        } else {
            assert!(done > previous.0 && done <= total);
            assert_eq!(previous.1, total);
        }
        previous = (done, total);
    })?;
    assert_eq!(transitions, ["Checking files", "Writing", "Verifying"]);
    assert_eq!(previous, (25 * MIB + 67 * SECTOR, 25 * MIB + 67 * SECTOR));
    assert_eq!(disk.metadata()?.len(), capacity);
    for offset in gaps {
        assert_eq!(bytes_at(&mut disk, offset, 1), [0x5a]);
    }
    inspect_gpt(&mut disk, capacity);

    let gpt = GptConfig::new()
        .only_valid_headers(true)
        .open_from_device(disk.try_clone()?)?;
    assert_eq!(gpt.partitions().len(), 9);
    let mut offset = MIB;
    let labels = [
        "EFI", "OS", "META", "VAULT", "WORKER", "NODE", "PYTHON", "RUST", "NATIVE",
    ];
    for (index, label) in labels.into_iter().enumerate() {
        let partition = &gpt.partitions()[&(index as u32 + 1)];
        assert_eq!(partition.name, format!("RUNFOB_{label}"));
        assert_eq!(
            partition.part_type_guid,
            if index == 0 { EFI } else { LINUX_FS }
        );
        assert_eq!(partition.first_lba * SECTOR, offset);
        let length = (partition.last_lba - partition.first_lba + 1) * SECTOR;
        assert!(length.is_multiple_of(MIB));
        let bytes = bytes_at(&mut disk, offset, length as usize);
        match label {
            "META" => {
                let (json, signature) = read_signed(&bytes[..])?;
                assert_eq!(json, release.json);
                assert_eq!(signature.as_slice(), release.signature);
                let verified =
                    Release::verify_with_key(&json, &signature, &fixtures::public_key())?;
                assert_eq!(verified.manifest, release.manifest);
                assert!(bytes[4 + json.len() + 64..].iter().all(|&b| b == 0));
            }
            "VAULT" => assert_eq!(bytes, *VAULT),
            _ => {
                let id = if label == "OS" {
                    "host".to_owned()
                } else {
                    label.to_ascii_lowercase()
                };
                let expected = payload(&id);
                assert_eq!(&bytes[..expected.len()], expected);
                assert!(bytes[expected.len()..].iter().all(|&b| b == 0));
                release.verify_reader(&id, &bytes[..])?;
            }
        }
        offset += length;
    }
    Ok(())
}

#[test]
fn download_uses_only_boot_components_from_the_cache() -> Result<()> {
    let (release, dir) = stage(tiny);
    for id in ["worker", "node", "python", "rust", "native"] {
        fs::remove_file(dir.path().join(&release.component(id)?.filename))?;
    }
    let tools = ["node".to_owned(), "rust".to_owned()];
    let image = Image {
        release: &release,
        dir: dir.path(),
        vault: &VAULT,
        tools: &tools,
        delivery: Delivery::Download,
    };
    let capacity = minimum_bytes(&release, &tools, Delivery::Download)?;
    let mut disk = target(capacity);
    image.write(&mut disk, capacity, |_, _, _| {})?;
    inspect_gpt(&mut disk, capacity);
    let gpt = GptConfig::new().open_from_device(disk)?;
    assert_eq!(gpt.partitions().len(), 4);
    assert_eq!(gpt.partitions()[&4].name, "RUNFOB_VAULT");
    Ok(())
}

#[test]
fn large_device_uses_its_last_sector_and_saturates_the_protective_mbr() -> Result<()> {
    let release = fixtures::release(b"armchair drive");
    let layout = Layout::new(&release, &[], Delivery::Preload)?;
    // The table writer also rejects a drive with insufficient usable LBAs.
    assert!(Tables::build(MIB, &layout.partitions).is_err());
    let capacity = (1_u64 << 42) + SECTOR;
    let mut tables = Tables::build(capacity, &layout.partitions)?;
    inspect_gpt(&mut tables, capacity);
    assert_eq!(tables.seek(SeekFrom::End(-512))?, capacity - SECTOR);
    assert_eq!(tables.seek(SeekFrom::Current(1))?, capacity - SECTOR + 1);
    assert!(tables.seek(SeekFrom::End(1)).is_err());
    tables.seek(SeekFrom::Start(MIB))?;
    assert!(tables.write_all(&[0]).is_err());
    assert!(tables.read_exact(&mut [0]).is_err());
    Ok(())
}

#[test]
fn boot_rejects_bad_lengths_truncation_and_an_untrusted_signature() -> Result<()> {
    let release = fixtures::release(b"test release");
    let mut encoded = encode_meta(&release);
    let end = 4 + release.json.len() + SIGNATURE;
    for cut in [0, 3, 4, end - SIGNATURE - 1, end - 1] {
        assert!(read_meta(&encoded[..cut]).is_err());
    }
    // A valid test signature must never be treated as a production signature.
    assert!(read_meta(&encoded[..]).is_err());
    encoded[end - 1] ^= 0x80;
    let (json, sig) = read_signed(&encoded[..])?;
    assert!(Release::verify_with_key(&json, &sig, &fixtures::public_key()).is_err());
    for length in [0, MAX_JSON as u32 + 1, u32::MAX] {
        let mut bytes = Cursor::new(length.to_le_bytes());
        assert!(read_meta(&mut bytes).is_err());
        assert_eq!(bytes.position(), 4);
    }
    Ok(())
}

#[test]
fn invalid_inputs_leave_even_the_last_sector_untouched() -> Result<()> {
    let (release, dir) = stage(tiny);
    let tools = ["native".to_string()];
    let capacity = minimum_bytes(&release, &tools, Delivery::Preload)?;
    let sentinel = vec![0x75; capacity as usize];

    // Keep the advertised and actual sizes equal so a length mismatch cannot
    // mask a missing minimum-capacity check.
    let short = capacity - SECTOR;
    let mut undersized = target(short);
    let expected = &sentinel[..short as usize];
    undersized.write_all(expected)?;
    let image = Image {
        release: &release,
        dir: dir.path(),
        vault: &VAULT,
        tools: &tools,
        delivery: Delivery::Preload,
    };
    let error = image
        .write(&mut undersized, short, |phase, _, _| {
            assert_ne!(phase, "Writing", "undersized target reached the writer");
        })
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("target needs at least {capacity} bytes")
    );
    assert_eq!(undersized.metadata()?.len(), short);
    assert!(bytes_at(&mut undersized, 0, expected.len()) == expected);

    let mut disk = target(capacity);
    disk.write_all(&sentinel)?;
    let mut reject = |dir: &Path, vault: &[u8], tools: &[String], capacity: u64| {
        let image = Image {
            dir,
            vault,
            tools,
            ..image
        };
        let result = image.write(&mut disk, capacity, |phase, _, _| {
            assert_eq!(phase, "Checking files")
        });
        assert!(result.is_err());
    };

    for bad in [
        0,
        capacity - SECTOR,
        capacity + 1,
        capacity + SECTOR,
        1 << 63,
    ] {
        reject(dir.path(), &VAULT, &tools, bad);
    }
    for bad in [
        vec!["../node"],
        vec!["worker"],
        vec!["NODE"],
        vec!["python", "python"],
        vec!["node", "python", "rust", "native", "other"],
    ] {
        let bad: Vec<String> = bad.into_iter().map(String::from).collect();
        reject(dir.path(), &VAULT, &bad, capacity);
        assert!(minimum_bytes(&release, &bad, Delivery::Download).is_err());
        assert!(extents(&release, &bad, Delivery::Preload).is_err());
    }
    reject(dir.path(), &VAULT[..400], &tools, capacity);
    reject(dir.path(), &vec![0; VAULT_BYTES as usize], &tools, capacity);
    reject(&dir.path().join("missing"), &VAULT, &tools, capacity);
    reject(&dir.path().join("efi.img"), &VAULT, &tools, capacity);
    let path = dir.path().join("native.squashfs");
    for invalid in [b"short".as_slice(), b"native!", b"broken"] {
        fs::write(&path, invalid)?;
        reject(dir.path(), &VAULT, &tools, capacity);
    }
    fs::remove_file(&path)?;
    reject(dir.path(), &VAULT, &tools, capacity);
    fs::create_dir(&path)?;
    reject(dir.path(), &VAULT, &tools, capacity);
    assert_eq!(bytes_at(&mut disk, 0, capacity as usize), sentinel);
    Ok(())
}

#[cfg(unix)]
#[test]
fn staging_symlinks_are_rejected_even_for_signed_contents() -> Result<()> {
    use std::os::unix::fs::symlink;
    let (release, dir) = stage(tiny);
    let other = TempDir::new()?;
    let link = other.path().join("folder");
    symlink(dir.path(), &link)?;
    let mut image = Image {
        release: &release,
        dir: &link,
        vault: &VAULT,
        tools: &[],
        delivery: Delivery::Download,
    };
    let capacity = minimum_bytes(&release, &[], image.delivery)?;
    let mut disk = target(capacity);
    assert!(image.write(&mut disk, capacity, |_, _, _| {}).is_err());

    let source = dir.path().join("efi.img");
    let external = other.path().join("efi.img");
    fs::rename(&source, &external)?;
    symlink(&external, &source)?;
    image.dir = dir.path();
    assert!(image.write(&mut disk, capacity, |_, _, _| {}).is_err());
    Ok(())
}

#[test]
fn both_read_and_write_access_are_required() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    let mut file = NamedTempFile::new()?;
    file.as_file().set_len(capacity)?;
    // A non-file handle has no meaningful filesystem length. Even when an
    // adapter supplies capacity, the first sector still has to be readable.
    #[cfg(unix)]
    {
        let empty = TempDir::new()?;
        let mut directory = File::open(empty.path())?;
        assert!(image.write(&mut directory, capacity, |_, _, _| {}).is_err());
        assert_eq!(fs::read_dir(empty.path())?.count(), 0);
    }
    for mut bad in [
        File::open(file.path())?,
        File::options().write(true).open(file.path())?,
    ] {
        assert!(image.write(&mut bad, capacity, |_, _, _| {}).is_err());
    }
    assert!(
        bytes_at(&mut file, 0, capacity as usize)
            .iter()
            .all(|&b| b == 0)
    );
    Ok(())
}

#[test]
fn replacing_a_path_after_preflight_does_not_replace_the_open_source() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    let mut disk = target(capacity);
    let source = dir.path().join("efi.img");
    image.write(&mut disk, capacity, |phase, n, _| {
        if phase == "Writing" && n == 0 {
            fs::rename(&source, dir.path().join("moved")).unwrap();
            fs::write(&source, b"dud").unwrap();
        }
    })?;
    assert_eq!(bytes_at(&mut disk, MIB, 3), b"efi");
    Ok(())
}

#[test]
fn changed_source_fails_before_publishing_the_partition_map() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Preload)?;
    let mut disk = target(capacity);
    let source = dir.path().join("worker.squashfs");
    let result = image.write(&mut disk, capacity, |phase, n, _| {
        if phase == "Writing" && n == 0 {
            fs::write(&source, b"broken").unwrap();
        }
    });
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("SHA-256 mismatch"), "{error}");
    assert_eq!(bytes_at(&mut disk, SECTOR, 8), [0; 8]);
    assert_eq!(bytes_at(&mut disk, capacity - SECTOR, 8), [0; 8]);
    Ok(())
}

#[test]
fn corruption_of_any_written_region_fails_readback() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    let mut disk = target(capacity);
    let mut fault = disk.try_clone()?;
    for (offset, expected) in [
        (0, "protective MBR"),
        (SECTOR, "primary GPT"),
        (2 * SECTOR, "primary GPT"),
        (MIB, "SHA-256 mismatch"),
        (MIB + 3, "padding"),
        (2 * MIB, "RUNFOB_OS"),
        (3 * MIB + 4, "RUNFOB_META"),
        (4 * MIB + 1234, "RUNFOB_VAULT"),
        (capacity - 33 * SECTOR, "backup GPT"),
        (capacity - 1, "backup GPT"),
    ] {
        let result = image.write(&mut disk, capacity, |phase, n, _| {
            if phase == "Verifying" && n == 0 {
                let b = bytes_at(&mut fault, offset, 1)[0];
                fault.seek(SeekFrom::Start(offset)).unwrap();
                fault.write_all(&[b ^ 1]).unwrap();
            }
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains(expected), "{offset}: {error}");
    }
    Ok(())
}

#[test]
fn disconnected_client_aborts_at_the_next_callback() -> Result<()> {
    // The first file spans several verification callbacks. A disconnected
    // consumer must never be called a second time within the same file.
    let (release, dir) = stage(|id| {
        if id == "efi" {
            b"efi".repeat(65536)
        } else {
            tiny(id)
        }
    });
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    for (phase, after) in [
        ("Checking files", 0),
        ("Checking files", 1),
        ("Writing", 0),
        ("Writing", MIB),
        ("Verifying", MIB),
    ] {
        let mut disk = target(capacity);
        let mut disconnected = false;
        let result = image.write_checked(&mut disk, capacity, |current, done, _| {
            assert!(!disconnected, "callback after disconnect");
            if current == phase && done >= after {
                disconnected = true;
                anyhow::bail!("IPC disconnected");
            }
            Ok(())
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(
            disconnected && error.contains("IPC disconnected"),
            "{error}"
        );
        if phase != "Verifying" {
            assert_eq!(bytes_at(&mut disk, SECTOR, 8), [0; 8]);
            assert_eq!(bytes_at(&mut disk, 2 * MIB, 4), [0; 4]);
            let first = bytes_at(&mut disk, MIB, 3);
            if phase == "Writing" && after == MIB {
                assert_eq!(first, b"efi");
            } else {
                assert_eq!(first, [0; 3]);
            }
        }
    }
    Ok(())
}

#[test]
fn changed_target_geometry_is_detected_before_writes_and_after_readback() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    for change in ["Checking files", "Writing", "Verifying"] {
        let mut disk = target(capacity);
        let other = disk.try_clone()?;
        let result = image.write(&mut disk, capacity, |phase, done, _| {
            if phase == change && done == 0 {
                other.set_len(capacity + SECTOR).unwrap();
            }
        });
        let error = format!("{:#}", result.unwrap_err());
        assert!(error.contains("target file size changed"), "{error}");
        if change == "Checking files" {
            assert_eq!(bytes_at(&mut disk, MIB, 3), [0; 3]);
        }
    }
    Ok(())
}

#[test]
fn a_non_file_handle_keeps_its_adapter_capacity() -> Result<()> {
    // Windows can report a pipe as a regular file. A temporary directory
    // provides a predictable non-file handle without opening a physical drive.
    let dir = TempDir::new()?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    let handle = options.open(dir.path())?;
    assert!(handle.metadata()?.is_dir());
    check_target_length(&handle, SECTOR)
}

#[test]
fn interrupted_source_and_short_readback_never_report_success() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    let source = dir.path().join("efi.img");
    for when in ["Verifying", "Writing"] {
        let mut disk = target(capacity);
        let other = disk.try_clone()?;
        let result = image.write(&mut disk, capacity, |phase, done, total| {
            assert!(phase != "Verifying" || done < total);
            if phase == when && done == 0 {
                if phase == "Verifying" {
                    other.set_len(MIB + SECTOR).unwrap();
                } else {
                    fs::write(&source, b"e").unwrap();
                }
            }
        });
        let error = result.unwrap_err();
        assert!(
            format!("{error:#}").contains(&format!("{when} RUNFOB_EFI")),
            "{error:#}"
        );
        assert_eq!(
            error.downcast_ref::<io::Error>().map(io::Error::kind),
            Some(io::ErrorKind::UnexpectedEof),
            "{error:#}"
        );
    }
    Ok(())
}

#[test]
fn disconnect_after_flush_stops_before_verification() -> Result<()> {
    let (release, dir) = stage(tiny);
    let (image, capacity) = plain_image(&release, &dir, Delivery::Download)?;
    let mut disk = target(capacity);
    let result = image.write_checked(&mut disk, capacity, |phase, done, total| {
        assert_ne!(phase, "Verifying");
        ensure!(phase != "Writing" || done < total, "disconnected");
        Ok(())
    });
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("drive incomplete or unverified") && error.contains("disconnected"));
    Ok(())
}
