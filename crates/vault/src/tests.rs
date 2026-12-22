use super::*;
use runfob_core::{Delivery, Run, Sample, Scope, Settings, Step, VERSION};

// Only injected through private helpers. Public create/save always use LOG_N.
const TEST_COST: u8 = 10;
const TOKEN: &str = "synthetic-runner-credential-for-tests-only";
const PHRASE: &str = "test USB unlock phrase";
fn key() -> Secret {
    Secret::new(PHRASE)
}

fn profile() -> Profile {
    Profile {
        schema: 1,
        generation: 1,
        id: "c2a04881-a4e0-4512-b64f-81b9820a213c".into(),
        version: VERSION.into(),
        scope: Scope::Repository {
            owner: "octo".into(),
            repo: "example".into(),
        },
        credential: Credential::Token {
            token: Secret::new(TOKEN),
        },
        wifi: None,
        keyboard: "us".into(),
        labels: vec!["build".into()],
        tools: vec!["native".into()],
        delivery: Delivery::Preload,
        settings: Settings::default(),
        download_token: None,
        history: vec![],
    }
}

fn install(image: &mut [u8], profile: &Profile, passphrase: &Secret) -> Record {
    let start = ((profile.generation - 1) % 2) as usize * SLOT;
    let slot = &mut image[start..start + SLOT];
    let record = seal(&mut slot[SECTOR..], profile, passphrase, TEST_COST).unwrap();
    slot[..SECTOR].copy_from_slice(&record.header(COMMITTED));
    record
}

fn fresh() -> Cursor<Vec<u8>> {
    let mut image = vec![0; VAULT_BYTES as usize];
    install(&mut image, &profile(), &key());
    Cursor::new(image)
}

#[test]
fn production_image_round_trips_as_standard_binary_age_and_hides_secrets() -> Result<()> {
    let image = create(&profile(), &key())?;
    check_image(&image)?;
    let length = u32::from_le_bytes(image[16..20].try_into()?) as usize;
    let payload = &image[SECTOR..SECTOR + length];
    for secret in [PHRASE, TOKEN] {
        assert!(
            !payload
                .windows(secret.len())
                .any(|w| w == secret.as_bytes())
        );
    }
    assert!(payload.starts_with(b"age-encryption.org/v1\n-> scrypt "));
    assert!(
        payload
            .split(|b| *b == b'\n')
            .nth(1)
            .unwrap()
            .ends_with(b" 18")
    );
    let mut identity = scrypt::Identity::new(PHRASE.to_owned().into());
    identity.set_max_work_factor(LOG_N);
    let stream = Decryptor::new(payload)?.decrypt(std::iter::once(&identity as &dyn Identity))?;
    let json: serde_json::Value = serde_json::from_reader(stream)?;
    assert_eq!(json, serde_json::to_value(profile())?);
    Ok(())
}

#[test]
fn multi_chunk_history_is_bounded_and_authenticated_to_the_final_tag() -> Result<()> {
    let mut p = profile();
    p.scope = Scope::Organization {
        org: "octo".into(),
        group_id: 17,
    };
    p.credential = Credential::App {
        client_id: "example".into(),
        installation_id: 8,
        private_key: Secret::new("-----BEGIN PRIVATE KEY-----\nfixture\n-----END PRIVATE KEY-----"),
    };
    p.wifi = Some(Wifi {
        ssid: "test".into(),
        password: Secret::new("test wifi key"),
    });
    p.delivery = Delivery::Download;
    p.download_token = Some(Secret::new("only-for-downloads"));
    p.settings.keep_history = true;
    let mut small = [0; SECTOR];
    assert!(seal(&mut small, &p, &key(), TEST_COST).is_err());
    p.history = (1..=4)
        .map(|id| Run {
            id,
            slot: 1,
            duration_secs: 120,
            steps: vec![
                Step {
                    name: "test".repeat(45),
                    ..Step::default()
                };
                100
            ],
            samples: (0..120)
                .map(|elapsed_secs| Sample {
                    elapsed_secs,
                    cpu_pct: Some(33.5),
                    ..Sample::default()
                })
                .collect(),
            ..Run::default()
        })
        .collect();
    p.validate()?;
    let error = seal(&mut small, &p, &key(), TEST_COST).unwrap_err();
    assert!(error.to_string().contains("bounded vault slot"));
    let mut disk = Cursor::new(vec![0; VAULT_BYTES as usize]);
    let record = install(disk.get_mut(), &p, &key());
    assert!(record.length > 65536);
    let restored = unlock(&mut disk, &key())?;
    assert_eq!(serde_json::to_value(restored)?, serde_json::to_value(&p)?);
    disk.get_mut()[SECTOR + record.length - 1] ^= 1;
    assert!(unlock(&mut disk, &key()).is_err());
    Ok(())
}

#[test]
fn saves_to_a_real_file_and_preserves_the_previous_slot() -> Result<()> {
    let image = fresh().into_inner();
    let mut file = tempfile::tempfile()?;
    file.write_all(&image)?;
    let mut rotated = profile();
    rotated.credential = Credential::Token {
        token: Secret::new("other-token"),
    };
    assert!(save(&mut file, &rotated, &key()).is_err());
    assert!(save(&mut file, &profile(), &Secret::new("wrong password")).is_err());
    let mut after = vec![0; VAULT_BYTES as usize];
    file.rewind()?;
    file.read_exact(&mut after)?;
    assert!(after == image);
    let mut changed = profile();
    changed.settings.workers = 2;
    assert_eq!(save(&mut file, &changed, &key())?, 2);
    let recovered = unlock(&mut file, &key())?;
    assert_eq!(recovered.settings, changed.settings);
    assert_eq!(recovered.generation, 2);
    let mut first = vec![0; SLOT];
    file.rewind()?;
    file.read_exact(&mut first)?;
    assert!(first == image[..SLOT]);
    Ok(())
}

#[test]
fn rejects_unsafe_input_before_writing() -> Result<()> {
    for invalid in [
        "short",
        "12345678901",
        "has\na-newline",
        "a-tab\there-is-bad",
        &"x".repeat(257),
    ] {
        assert!(create(&profile(), &Secret::new(invalid)).is_err());
    }
    validate_passphrase(&Secret::new("x".repeat(12)))?;
    validate_passphrase(&Secret::new("é".repeat(128)))?;
    let mut bad = profile();
    bad.generation = 2;
    assert!(create(&bad, &key()).is_err());
    bad.generation = 1;
    bad.schema = 999;
    assert!(create(&bad, &key()).is_err());
    let mut disk = fresh();
    let before = disk.get_ref().clone();
    assert!(update(&mut disk, &bad, &key(), TEST_COST, |_| panic!()).is_err());
    assert!(before == *disk.get_ref());
    Ok(())
}

#[test]
fn image_gate_rejects_plaintext_wrong_size_noninitial_or_dirty_unused_bytes() {
    let mut image = fixtures::image();
    check_image(&image).unwrap();
    assert!(check_image(&image[..image.len() - 1]).is_err());
    let header = read_header(&mut Cursor::new(&image), 0).unwrap();
    for index in [
        0,
        1,
        8,
        16,
        20,
        32,
        SECTOR,
        SECTOR + 30,
        SLOT - 1,
        SLOT,
        image.len() - 1,
    ] {
        let saved = image[index];
        image[index] = if index == 0 { 0 } else { 0xff };
        assert!(check_image(&image).is_err(), "offset {index}");
        image[index] = saved;
    }
    let mut record = Record::parse(&header, 0).unwrap().unwrap();
    record.generation = 3;
    image[..SECTOR].copy_from_slice(&record.header(COMMITTED));
    assert!(check_image(&image).is_err());
    image.fill(0);
    image[..TOKEN.len()].copy_from_slice(TOKEN.as_bytes());
    assert!(check_image(&image).is_err());
}

#[test]
fn malformed_lengths_and_headers_are_rejected_before_decryption() {
    let mut source = Cursor::new(vec![0; VAULT_BYTES as usize]);
    assert!(unlock(&mut source, &key()).is_err());
    for (generation, length) in [
        (0, 100),
        (1, 0),
        (1, SLOT),
        (1, u32::MAX as usize),
        (2, 100),
    ] {
        let record = Record { generation, length };
        source.get_mut()[..SECTOR].copy_from_slice(&record.header(COMMITTED));
        assert!(latest(&mut source).is_err());
    }
    let tiny = Record {
        generation: 1,
        length: 10,
    };
    source.get_mut()[..SECTOR].copy_from_slice(&tiny.header(COMMITTED));
    source.get_mut()[SECTOR..SECTOR + 5].copy_from_slice(b"\n--- ");
    assert!(unlock(&mut source, &key()).is_err());
    assert!(envelope(&[0; 1024]).is_err());
    let gap = Record {
        generation: 4,
        ..tiny
    };
    source.get_mut()[SLOT..SLOT + SECTOR].copy_from_slice(&gap.header(COMMITTED));
    assert!(latest(&mut source).is_err());
    source.get_mut().push(0);
    assert!(unlock(&mut source, &key()).is_err());
    source.get_mut().truncate(VAULT_BYTES as usize - 1);
    assert!(unlock(&mut source, &key()).is_err());
}

#[test]
fn secret_errors_are_redacted_and_each_ciphertext_is_fresh() {
    let mut disk = fresh();
    let before = disk.get_ref()[SECTOR..SECTOR + 256].to_vec();
    let record = install(disk.get_mut(), &profile(), &key());
    assert_ne!(&disk.get_ref()[SECTOR..SECTOR + 256], before);
    let err = unlock(&mut disk, &Secret::new("wrong passphrase")).unwrap_err();
    for value in [PHRASE, TOKEN, "wrong passphrase"] {
        assert!(!format!("{err:#}").contains(value));
    }
    let last = SECTOR + record.length - 1;
    disk.get_mut()[last] ^= 1;
    assert!(unlock(&mut disk, &key()).is_err());
    disk.get_mut()[last] ^= 1;
    let forged = Record {
        generation: 3,
        ..record
    };
    disk.get_mut()[..SECTOR].copy_from_slice(&forged.header(COMMITTED));
    assert!(
        unlock(&mut disk, &key())
            .unwrap_err()
            .to_string()
            .contains("generation")
    );
    let mut invalid = profile();
    invalid.schema = 777;
    install(disk.get_mut(), &invalid, &key());
    assert!(unlock(&mut disk, &key()).is_err());
}

#[test]
fn hostile_work_factor_and_corrupt_age_header_are_refused() {
    let mut disk = fresh();
    let bytes = &mut disk.get_mut()[SECTOR..SECTOR * 2];
    let mac = bytes.windows(5).position(|w| w == b"\n--- ").unwrap() + 1;
    let nonce = mac + 47 + 1;
    // Keep a valid recipient stanza while truncating each subsequent field.
    for boundary in [mac - 2, mac + 3, nonce, nonce + 16, nonce + 31] {
        assert!(
            matches!(envelope(&bytes[..boundary]), Err(e) if e.to_string() == "Truncated age message")
        );
    }
    let end = bytes.windows(4).position(|w| w == b" 10\n").unwrap();
    bytes[end + 1..end + 3].copy_from_slice(b"62");
    assert!(unlock(&mut disk, &key()).is_err());
    disk.get_mut()[SECTOR + end + 1..SECTOR + end + 3].copy_from_slice(b"xx");
    assert!(unlock(&mut disk, &key()).is_err());
    disk.get_mut()[SECTOR + end + 1..SECTOR + end + 3].copy_from_slice(b"10");
    disk.get_mut()[SECTOR] ^= 1;
    assert!(unlock(&mut disk, &key()).is_err());
}

#[test]
fn rejects_truncated_stream_and_authenticated_malformed_json_without_leaking_it() -> Result<()> {
    let mut disk = fresh();
    let mut record = latest(&mut disk)?;
    record.length -= 1;
    disk.get_mut()[..SECTOR].copy_from_slice(&record.header(COMMITTED));
    assert!(unlock(&mut disk, &key()).is_err());
    let mut recipient = scrypt::Recipient::new(recipient_secret(&key()));
    recipient.set_work_factor(TEST_COST);
    let mut ciphertext = vec![];
    let mut writer = Encryptor::with_recipients(std::iter::once(&recipient as &dyn Recipient))?
        .wrap_output(&mut ciphertext)?;
    writer.write_all(format!(r#"{{"{TOKEN}":1}}"#).as_bytes())?;
    writer.finish()?;
    record.length = ciphertext.len();
    let error = open(&ciphertext, record, &key()).unwrap_err();
    assert_eq!(format!("{error:#}"), "Invalid profile format");
    Ok(())
}

#[test]
fn does_not_retry_older_credentials_if_a_committed_profile_is_corrupt() -> Result<()> {
    let mut disk = fresh();
    let mut next = profile();
    next.generation = 2;
    let other = Secret::new("different unlock key");
    let second = install(disk.get_mut(), &next, &other);
    assert!(unlock(&mut disk, &key()).is_err());
    assert_eq!(unlock(&mut disk, &other)?.generation, 2);
    disk.get_mut()[SLOT + SECTOR + second.length - 1] ^= 1;
    assert!(unlock(&mut disk, &key()).is_err());
    assert!(unlock(&mut disk, &other).is_err());
    disk.get_mut()[SLOT + 4] ^= 1;
    assert!(unlock(&mut disk, &key()).is_err());
    Ok(())
}

#[test]
fn rejects_stale_identity_scope_wifi_tokens_and_app_key_changes() {
    let mut previous = profile();
    previous.wifi = Some(Wifi {
        ssid: "test".into(),
        password: Secret::new("test wifi key"),
    });
    previous.download_token = Some(Secret::new("download only"));
    assert_eq!(next_generation(&previous, &previous).unwrap(), 2);
    let rejected = |edit: fn(&mut Profile)| {
        let mut changed = previous.clone();
        edit(&mut changed);
        assert!(next_generation(&previous, &changed).is_err());
    };
    rejected(|p| p.id.push('x'));
    rejected(|p| p.version.push('x'));
    rejected(|p| p.generation += 1);
    rejected(|p| {
        p.scope = Scope::Organization {
            org: "octo".into(),
            group_id: 1,
        }
    });
    rejected(|p| {
        p.credential = Credential::Token {
            token: Secret::new("different"),
        }
    });
    rejected(|p| p.wifi.as_mut().unwrap().password = Secret::new("different"));
    rejected(|p| p.wifi = None);
    rejected(|p| p.download_token = None);
    let app = |id: &str, installation_id: u64, secret: &str| Credential::App {
        client_id: id.into(),
        installation_id,
        private_key: Secret::new(secret),
    };
    let base = app("abc", 1, "key");
    assert!(same_credentials(&base, &base));
    for other in [
        app("xyz", 1, "key"),
        app("abc", 2, "key"),
        app("abc", 1, "rotated"),
        profile().credential,
    ] {
        assert!(!same_credentials(&base, &other));
    }
    previous.generation = u64::MAX;
    assert!(next_generation(&previous, &previous).is_err());
}

#[test]
fn alternates_slots_and_detects_conflicting_saves() -> Result<()> {
    let mut disk = fresh();
    let mut p = profile();
    for generation in 2..=4 {
        p.settings.sound = !p.settings.sound;
        let old = latest(&mut disk)?.offset() as usize;
        let before = disk.get_ref()[old..old + SLOT].to_vec();
        let actual = update(&mut disk, &p, &key(), TEST_COST, |_| Ok(()))?;
        assert_eq!(actual, generation);
        assert!(disk.get_ref()[old..old + SLOT] == before);
        assert!(update(&mut disk, &p, &key(), TEST_COST, |_| panic!()).is_err());
        p.generation = actual;
        let live = unlock(&mut disk, &key())?;
        assert_eq!(live.generation, actual);
        assert_eq!(live.settings, p.settings);
    }
    Ok(())
}

#[test]
fn failed_flush_or_readback_never_disturbs_the_active_slot() -> Result<()> {
    #[derive(Clone, Copy)]
    enum Fault {
        InvalidateFlush,
        StageFlush,
        CommitFlush,
        RollbackFlush,
        InvalidateHeader,
        StageHeader,
        CommitHeader,
        Ciphertext,
        Padding,
        Normal,
        Retry,
    }
    use Fault::*;
    let mut original = fresh();
    let mut active = profile();
    active.generation = 2;
    install(original.get_mut(), &active, &key());
    for fault in [
        InvalidateFlush,
        StageFlush,
        CommitFlush,
        RollbackFlush,
        InvalidateHeader,
        StageHeader,
        CommitHeader,
        Ciphertext,
        Padding,
        Normal,
        Retry,
    ] {
        let mut disk = original.clone();
        if matches!(fault, Retry) {
            // Resume after an earlier power loss invalidated the inactive slot.
            disk.get_mut()[0] = 0;
        }
        let mut flushes = 0;
        let result = update(&mut disk, &active, &key(), TEST_COST, |disk| {
            flushes += 1;
            match (fault, flushes) {
                (InvalidateFlush, 1)
                | (StageFlush, 2)
                | (CommitFlush, 3)
                | (RollbackFlush, 3..=4) => {
                    return Err(io::Error::other("flush failed"));
                }
                (StageHeader, 2) | (CommitHeader, 3) | (InvalidateHeader, 1) => {
                    disk.get_mut()[8] ^= 1
                }
                (Ciphertext, 2) => disk.get_mut()[SECTOR + 100] ^= 1,
                (Padding, 2) => disk.get_mut()[SLOT - 1] ^= 1,
                _ => {}
            }
            Ok(())
        });
        assert!(disk.get_ref()[SLOT..] == original.get_ref()[SLOT..]);
        if matches!(fault, Normal | Retry) {
            assert_eq!(result?, 3);
            assert_eq!(unlock(&mut disk, &key())?.generation, 3);
            continue;
        }
        let error = result.unwrap_err();
        if matches!(fault, RollbackFlush) {
            assert!(error.to_string().contains("uncertain"));
        }
        assert_eq!(unlock(&mut disk, &key())?.generation, 2);
    }
    Ok(())
}

// Simulate a device that reports its full size but stops partway through an
// operation. A write fault is transient, so rollback can reach the same disk.
struct FaultDisk {
    disk: Cursor<Vec<u8>>,
    readable: usize,
    writable: Option<usize>,
}
impl Seek for FaultDisk {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.disk.seek(pos)
    }
}
impl Read for FaultDisk {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let max = self.readable.min(buf.len());
        let bytes = self.disk.read(&mut buf[..max])?;
        self.readable -= bytes;
        Ok(bytes)
    }
}
impl Write for FaultDisk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.writable == Some(0) {
            self.writable = None;
            return Err(io::Error::other("write interrupted"));
        }
        let max = self.writable.unwrap_or(usize::MAX).min(bytes.len());
        let n = self.disk.write(&bytes[..max])?;
        if let Some(budget) = self.writable.as_mut() {
            *budget -= n;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn short_reads_and_interrupted_sector_or_payload_writes() -> Result<()> {
    let mut source = FaultDisk {
        disk: fresh(),
        readable: 0,
        writable: None,
    };
    for bytes in [0, SECTOR - 1, SECTOR * 2 - 1, SECTOR * 2 + 5] {
        source.readable = bytes;
        let error = unlock(&mut source, &key()).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }
    source.readable = usize::MAX;
    for bytes in [0, 1, SECTOR - 1, SECTOR + 7, SLOT + 1] {
        source.writable = Some(bytes);
        assert!(update(&mut source, &profile(), &key(), TEST_COST, Write::flush).is_err());
        assert_eq!(unlock(&mut source, &key())?.generation, 1);
    }
    Ok(())
}
