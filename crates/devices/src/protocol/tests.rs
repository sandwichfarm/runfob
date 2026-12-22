use super::*;
use runfob_release::fixtures;
use std::{
    fs,
    io::{Cursor, Seek, SeekFrom, pipe},
    sync::OnceLock,
};

fn device() -> Device {
    Device {
        id: "opaque-hardware-identity".into(),
        model: "Flash".into(),
        serial: "ABCD8c42".into(),
        bytes: 32 * 1024 * 1024,
        volumes: vec!["ARCHIVE".into()],
    }
}

fn inventory(exclude: &[PathBuf]) -> Result<Vec<Device>> {
    assert!(exclude.len() >= 3);
    assert!(exclude.iter().all(|p| p.is_absolute() && p.exists()));
    Ok(vec![device()])
}

fn changed(_: &[PathBuf]) -> Result<Vec<Device>> {
    let mut swapped = device();
    swapped.id.push('2');
    Ok(vec![swapped])
}

fn verify(json: &[u8], signature: &[u8]) -> Result<Release> {
    Release::verify_with_key(json, signature, &fixtures::public_key())
}

fn vault() -> &'static [u8] {
    static DATA: OnceLock<Vec<u8>> = OnceLock::new();
    DATA.get_or_init(runfob_vault::fixtures::image)
}

fn release() -> &'static Release {
    static DATA: OnceLock<Release> = OnceLock::new();
    DATA.get_or_init(|| fixtures::release_with(|id| id.as_bytes().to_vec()))
}

fn request() -> Request {
    static DIGEST: OnceLock<[u8; 32]> = OnceLock::new();
    Request {
        version: 1,
        device: device(),
        confirmation: device().confirmation(),
        manifest: hex::encode(&release().json),
        signature: hex::encode(&release().signature),
        vault_digest: *DIGEST.get_or_init(|| Sha256::digest(vault()).into()),
        tools: vec!["rust".into(), "node".into()],
        delivery: Delivery::Preload,
    }
}

fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for component in &release().manifest.components {
        fs::write(dir.path().join(&component.filename), &component.id).unwrap();
    }
    dir
}

fn prepare(dir: &TempDir, delivery: Delivery) -> Result<Prepared<'_>> {
    let image = Image {
        release: release(),
        dir: dir.path(),
        vault: vault(),
        tools: &[],
        delivery,
    };
    Prepared::new(
        &device(),
        "ERASE 8C42",
        &image,
        &mut |_, _, _| {},
        verify,
        inventory,
    )
}

#[test]
fn round_trip_over_anonymous_pipes_writes_and_verifies_a_regular_file() {
    for delivery in [Delivery::Preload, Delivery::Download] {
        let dir = fixture();
        let tools = request().tools;
        let image = Image {
            release: release(),
            dir: dir.path(),
            vault: vault(),
            tools: &tools,
            delivery,
        };
        let mut job = Prepared::new(
            &device(),
            "ERASE 8C42",
            &image,
            &mut |phase, n, total| {
                assert_eq!(phase, "Checking files");
                assert!(n <= total);
            },
            verify,
            inventory,
        )
        .unwrap();
        let expected = if delivery == Delivery::Preload {
            vec!["efi", "host", "worker", "node", "rust"]
        } else {
            vec!["efi", "host"]
        };
        assert_eq!(
            job.request
                .files(release())
                .unwrap()
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let stage = tempfile::tempdir().unwrap();
        let path = stage.path().to_owned();
        let mut stage = Some(stage);
        let (mut helper_in, mut client_out) = pipe().unwrap();
        let (mut client_in, mut helper_out) = pipe().unwrap();
        std::thread::scope(|scope| {
            let handler = scope.spawn(move || {
                let mut disk = tempfile::tempfile()?;
                disk.set_len(device().bytes)?;
                serve(
                    &mut helper_in,
                    &mut helper_out,
                    &mut || stage.take().context("staging repeated"),
                    verify,
                    inventory,
                    &mut |actual, exclude, writer| {
                        assert_eq!(*actual, device());
                        let staged = exclude.last().unwrap();
                        assert_eq!(fs::read_dir(staged)?.count(), expected.len());
                        for id in &expected {
                            release().verify_file(
                                id,
                                &staged.join(&release().component(id)?.filename),
                            )?;
                        }
                        writer(&mut disk)
                    },
                )?;
                let mut gpt = [0; 8];
                for pos in [512, device().bytes - 512] {
                    disk.seek(SeekFrom::Start(pos))?;
                    disk.read_exact(&mut gpt)?;
                    assert_eq!(&gpt, b"EFI PART");
                }
                Ok::<_, anyhow::Error>(())
            });
            let mut phases = Vec::new();
            let response = job.exchange(
                &mut client_out,
                &mut client_in,
                &mut |phase, done, total| {
                    assert!(done <= total);
                    if phases.last().map(String::as_str) != Some(phase) {
                        phases.push(phase.to_owned());
                    }
                },
                inventory,
            );
            drop((client_in, client_out));
            handler.join().unwrap().unwrap();
            response.unwrap();
            assert_eq!(
                phases,
                ["Staging", "Checking files", "Writing", "Verifying"]
            );
        });
        assert!(!path.exists());
    }
}

#[test]
fn descriptor_validation_rejects_bad_signatures_selection_and_consent() {
    assert!(request().check(verify).is_ok());
    // The fixture signing key is never a trusted production key.
    assert!(request().check(Release::verify).is_err());
    let mut desc = request();
    desc.signature.replace_range(0..2, "zz");
    assert!(desc.check(verify).is_err());
    let mut desc = request();
    desc.manifest.push_str("00");
    assert!(desc.check(verify).is_err());
    let mut desc = request();
    desc.version = 2;
    assert!(desc.check(verify).is_err());
    let mut desc = request();
    desc.confirmation = "yes".into();
    assert!(desc.check(verify).is_err());
    let mut desc = request();
    desc.device.bytes = 1024 * 1024;
    assert!(desc.check(verify).is_err());
    desc.device.bytes = 1024 * 1024 + 1;
    assert!(desc.check(verify).is_err());
    let mut desc = request();
    desc.device.id = "/dev/not-a-selector".into();
    assert!(desc.check(verify).is_err());
    for id in ["rust", "../arbitrary", "worker", ""] {
        let mut desc = request();
        desc.tools.push(id.into());
        assert!(desc.check(verify).is_err());
    }
    let bad = Image {
        release: release(),
        dir: std::path::Path::new("."),
        vault: b"bad",
        tools: &[],
        delivery: Delivery::Download,
    };
    assert!(
        crate::write_with_progress(&device(), "ERASE 8C42", &bad, &mut |_, _, _| unreachable!())
            .is_err()
    );
}

#[test]
fn bounded_frames_reject_paths_truncation_and_invalid_lengths() {
    let mut json = serde_json::to_value(request()).unwrap();
    json["device_path"] = "/dev/example".into();
    let mut bytes = vec![];
    send(&mut bytes, &json).unwrap();
    assert!(receive::<Request>(&mut bytes.as_slice()).is_err());
    assert!(send(&mut Vec::new(), &"x".repeat(MAX_FRAME)).is_err());
    for len in [0_u32, 8, MAX_FRAME as u32 + 1, u32::MAX] {
        assert!(receive::<Request>(&mut len.to_le_bytes().as_slice()).is_err());
    }
    assert!(receive::<Request>(&mut [0_u8; 2].as_slice()).is_err());
}

fn prefix(desc: &Request) -> Vec<u8> {
    let mut encoded = Vec::new();
    send(&mut encoded, desc).unwrap();
    encoded
}

fn refused(data: &[u8], discover: Discover) -> String {
    let mut output = Vec::new();
    let scope = tempfile::tempdir().unwrap();
    let path = scope.path().to_owned();
    let mut scope = Some(scope);
    let result = serve(
        &mut &*data,
        &mut output,
        &mut || scope.take().context("staging repeated"),
        verify,
        discover,
        &mut |_, _, _| panic!("untrusted request reached device acquisition"),
    );
    assert!(!path.exists());
    format!("{:#}", result.unwrap_err())
}

#[test]
fn helper_never_acquires_before_reverification_and_live_consent() {
    let desc = request();
    let mut data = prefix(&desc);
    assert!(refused(&data, changed).contains("changed"));
    assert!(refused(&data, inventory).contains("fill whole buffer"));
    data.extend_from_slice(vault());
    let vault_end = data.len();
    data[vault_end - 1] ^= 1;
    assert!(refused(&data, inventory).contains("vault changed"));
    data[vault_end - 1] ^= 1;
    data.extend_from_slice(b"bad");
    assert!(refused(&data, inventory).contains("SHA-256 mismatch"));
    data.truncate(vault_end);
    for component in desc.files(release()).unwrap() {
        data.extend_from_slice(component.id.as_bytes());
    }
    assert!(refused(&data, inventory).contains("cancelled"));
    send(&mut data, &[0_u8; 16]).unwrap();
    assert!(refused(&data, inventory).contains("not confirmed"));
    let mut forged = request();
    forged.vault_digest = Sha256::digest(vec![0; VAULT_BYTES as usize]).into();
    let mut invalid = prefix(&forged);
    invalid.resize(invalid.len() + VAULT_BYTES as usize, 0);
    assert!(!refused(&invalid, inventory).is_empty());
}

#[test]
fn corrupt_component_and_truncated_verified_handle_stop_transfer() {
    let dir = fixture();
    let first = dir.path().join("efi.img");
    fs::write(&first, b"bad").unwrap();
    assert!(prepare(&dir, Delivery::Download).is_err());
    fs::write(&first, b"efi").unwrap();
    let mut job = prepare(&dir, Delivery::Download).unwrap();
    fs::write(first, b"e").unwrap();
    let mut sent = Vec::new();
    let mut ack = Vec::new();
    send(&mut ack, &Reply::Accepted).unwrap();
    assert!(
        job.exchange(&mut sent, &mut ack.as_slice(), &mut |_, _, _| {}, inventory)
            .is_err()
    );
    assert!(sent.len() > VAULT_BYTES as usize);
}

#[test]
fn setup_fails_closed_on_early_success_invalid_progress_and_replacement() {
    let phases = [
        Reply::Complete,
        Reply::Ready([5; 16]),
        Reply::Progress {
            phase: "Writing".into(),
            done: 2,
            total: 1,
        },
        Reply::Progress {
            phase: "Verifying".into(),
            done: 0,
            total: 0,
        },
        Reply::Progress {
            phase: "\x1b[2J".into(),
            done: 1,
            total: 1,
        },
    ];
    let run = |input: Vec<u8>, discover: Discover| {
        let mut job = Prepared {
            request: request(),
            vault: &[],
            files: Vec::new(),
            exclude: vec![std::env::current_dir().unwrap(); 3],
        };
        job.exchange(
            &mut Vec::new(),
            &mut Cursor::new(input),
            &mut |_, _, _| {},
            discover,
        )
        .unwrap_err()
    };
    let mut handshake = vec![];
    send(&mut handshake, &Reply::Accepted).unwrap();
    let mut wrong_stage = handshake.clone();
    send(&mut wrong_stage, &Reply::Complete).unwrap();
    assert!(
        run(wrong_stage, inventory)
            .to_string()
            .contains("handshake")
    );
    send(&mut handshake, &Reply::Ready([3; 16])).unwrap();
    assert!(
        run(handshake.clone(), changed)
            .to_string()
            .contains("changed")
    );
    for phase in phases {
        let mut input = handshake.clone();
        send(&mut input, &phase).unwrap();
        run(input, inventory);
    }
    let mut wrong = Vec::new();
    send(&mut wrong, &Reply::Complete).unwrap();
    assert!(run(wrong, inventory).to_string().contains("handshake"));
}

#[test]
fn no_elevation_for_unconfirmed_device_or_disconnected_session() {
    let mut dev = device();
    assert_eq!(dev.label(), "Flash · USB · 33.6 MB · …8C42 · ARCHIVE");
    dev.bytes = 8_000_000_000;
    assert!(dev.label().contains("8.0 GB"));
    dev.volumes.clear();
    assert!(dev.label().ends_with("no volumes"));
    for wrong in ["", "erase 8C42", "ERASE ABCD", " ERASE 8C42"] {
        assert!(confirm(&dev, wrong, &[dev.clone()]).is_err());
    }
    assert!(confirm(&dev, "ERASE 8C42", &[device()]).is_err());
    assert!(confirm(&dev, "ERASE 8C42", &[dev.clone(), dev.clone()]).is_err());
    let mut other = dev.clone();
    other.id = "different".into();
    other.serial = "other-8c42".into();
    assert!(crate::unique(&[dev, other]).is_empty());
    assert!(!crate::displayable("\u{202e}reordered"));
    assert!(!crate::displayable("   "));
    assert!(!crate::displayable(&"x".repeat(513)));
}

#[test]
fn privileged_failures_are_reported_without_revealing_local_paths() {
    for reason in [
        Failure::Request,
        Failure::Staging,
        Failure::Changed,
        Failure::Consent,
        Failure::Busy,
        Failure::Transfer,
        Failure::Eject,
        Failure::Cleanup,
    ] {
        let mut bytes = vec![];
        send(&mut bytes, &Reply::Failed(reason)).unwrap();
        let err = reply(&mut bytes.as_slice()).err().unwrap().to_string();
        assert!(!err.is_empty() && !err.contains('/'));
    }
    let mut output = vec![];
    let result = serve(
        &mut prefix(&request()).as_slice(),
        &mut output,
        &mut || anyhow::bail!("private path /secret"),
        verify,
        inventory,
        &mut |_, _, _| unreachable!(),
    );
    assert!(result.unwrap_err().to_string().contains("/secret"));
    let error = reply(&mut output.as_slice()).err().unwrap().to_string();
    assert!(error.contains("free space") && !error.contains("/secret"));
}

#[test]
fn verification_must_cover_the_full_written_length_in_order() {
    let mut state = Progress::default();
    assert!(state.advance("Verifying", 0, 3).is_err());
    assert!(state.advance("Checking files", 0, 0).is_err());
    assert!(state.advance("Checking files", 1, 3).is_err());
    state.advance("Checking files", 0, 3).unwrap();
    state.advance("Checking files", 2, 3).unwrap();
    assert!(state.advance("Checking files", 1, 3).is_err());
    assert!(state.advance("Checking files", 3, 5).is_err());
    state.advance("Checking files", 3, 3).unwrap();
    state.advance("Writing", 0, 5).unwrap();
    assert!(state.advance("Writing", 6, 5).is_err());
    state.advance("Writing", 5, 5).unwrap();
    assert!(state.advance("Verifying", 0, 4).is_err());
    state.advance("Verifying", 0, 5).unwrap();
    state.advance("Verifying", 5, 5).unwrap();
    assert_eq!(state.phase, PHASES.len());
    assert!(state.advance("Verifying", 0, 5).is_err());
}

#[test]
fn application_boundary_rejects_an_untrusted_release_before_staging() {
    // The test key authenticates our fixture but cannot authorize the
    // production writer. No native device access follows a failed signature.
    assert!(request().check(Release::verify).is_err());
    let mut output = vec![];
    assert!(crate::receive(&mut prefix(&request()).as_slice(), &mut output).is_err());
    assert!(matches!(
        receive::<Reply>(&mut output.as_slice()).unwrap(),
        Reply::Failed(Failure::Request)
    ));
}

#[test]
fn setup_reports_device_lock_failure_and_never_treats_it_as_success() {
    static TEST: crate::Operations = crate::Operations {
        verify,
        discover: inventory,
        staging: || Ok(tempfile::tempdir()?),
        acquire: |_, _, _| anyhow::bail!("private details"),
        launch: |exe, exchange| {
            assert_eq!(exe, std::env::current_exe()?.canonicalize()?);
            let (mut helper_in, mut client_out) = pipe()?;
            let (mut client_in, mut helper_out) = pipe()?;
            std::thread::scope(|scope| {
                let helper = scope.spawn(move || TEST.receive(&mut helper_in, &mut helper_out));
                let result = exchange(&mut client_out, &mut client_in);
                drop((client_in, client_out));
                assert_eq!(
                    helper.join().unwrap().unwrap_err().to_string(),
                    "private details"
                );
                result
            })
        },
    };
    let dir = fixture();
    let image = Image {
        release: release(),
        dir: dir.path(),
        vault: vault(),
        tools: &[],
        delivery: Delivery::Download,
    };
    let error = TEST
        .write(&device(), "ERASE 8C42", &image, &mut |_, _, _| {})
        .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains("USB operation stopped"));
    assert!(message.contains("Close files"));
    assert!(!message.contains("private details"));
}

#[test]
fn disconnected_client_aborts_before_the_first_destructive_write() {
    let desc = request();
    let (mut helper_in, mut client_out) = pipe().unwrap();
    let (mut client_in, mut helper_out) = pipe().unwrap();
    let handler = std::thread::spawn(move || {
        let mut disk = tempfile::tempfile().unwrap();
        disk.set_len(device().bytes).unwrap();
        disk.write_all(b"unchanged").unwrap();
        let err = serve(
            &mut helper_in,
            &mut helper_out,
            &mut || Ok(tempfile::tempdir()?),
            verify,
            inventory,
            &mut |_, _, writer| writer(&mut disk),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("setup disconnected"));
        disk.rewind().unwrap();
        let mut bytes = [0; 9];
        disk.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"unchanged");
    });
    send(&mut client_out, &desc).unwrap();
    assert!(matches!(reply(&mut client_in).unwrap(), Reply::Accepted));
    client_out.write_all(vault()).unwrap();
    for component in desc.files(release()).unwrap() {
        client_out.write_all(component.id.as_bytes()).unwrap();
    }
    let Reply::Ready(challenge) = reply(&mut client_in).unwrap() else {
        panic!("missing challenge")
    };
    // Closing the read half before acknowledging makes the first progress
    // notification fail deterministically, without relying on a timeout.
    drop(client_in);
    send(&mut client_out, &challenge).unwrap();
    drop(client_out);
    handler.join().unwrap();
}
