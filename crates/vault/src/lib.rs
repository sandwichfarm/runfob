//! Passphrase-protected, crash-consistent settings for the runfob profile partition.
//!
//! The partition consists of two equal slots. Each has a 512-byte commit record
//! followed by one binary age v1 message. The generation inside that message is
//! authoritative. The record mirrors it to select a single message at boot.
//! Uncommitted writes are ignored. A damaged committed message fails closed.
//! This cannot detect physical replacement with a complete older image.
#![forbid(unsafe_code)]

use age::{Decryptor, Encryptor, Identity, Recipient, scrypt, secrecy::SecretString};
use anyhow::{Context, Result, anyhow, ensure};
use runfob_core::{Credential, Profile, Secret, Wifi};
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use zeroize::Zeroizing;

/// Exact size of the dedicated profile partition, including both slots.
pub const VAULT_BYTES: u64 = 16 * 1024 * 1024;
const SLOT: usize = VAULT_BYTES as usize / 2;
const SECTOR: usize = 512;
const COMMITTED: u8 = 0xa5;
const MAGIC: &[u8; 7] = b"RUNFOB1";
// age uses scrypt r=8, p=1. Bound the scratch space to 256 MiB on every host.
const LOG_N: u8 = 18;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Record {
    generation: u64,
    length: usize,
}

impl Record {
    fn offset(self) -> u64 {
        ((self.generation - 1) % 2) * SLOT as u64
    }

    fn header(self, marker: u8) -> [u8; SECTOR] {
        let mut bytes = [0; SECTOR];
        bytes[0] = marker;
        bytes[1..8].copy_from_slice(MAGIC);
        bytes[8..16].copy_from_slice(&self.generation.to_le_bytes());
        bytes[16..20].copy_from_slice(&(self.length as u32).to_le_bytes());
        // Detect torn metadata before using its values to select or size a read.
        bytes[20..28].copy_from_slice(&(!self.generation).to_le_bytes());
        bytes[28..32].copy_from_slice(&(!(self.length as u32)).to_le_bytes());
        bytes
    }

    fn parse(header: &[u8; SECTOR], offset: u64) -> Result<Option<Self>> {
        if header[0] == 0 {
            return Ok(None);
        }
        let record = Self {
            generation: u64::from_le_bytes(header[8..16].try_into()?),
            length: u32::from_le_bytes(header[16..20].try_into()?) as usize,
        };
        ensure!(
            record.generation != 0
                && record.offset() == offset
                && (1..=SLOT - SECTOR).contains(&record.length)
                && header == &record.header(COMMITTED),
            "Damaged vault commit record"
        );
        Ok(Some(record))
    }
}

fn recipient_secret(passphrase: &Secret) -> SecretString {
    passphrase.expose().to_owned().into()
}

/// Validate passphrase length in UTF-8 bytes and reject control characters.
pub fn validate_passphrase(passphrase: &Secret) -> Result<()> {
    let value = passphrase.expose();
    ensure!(
        (12..=256).contains(&value.len()) && !value.chars().any(char::is_control),
        "Use a passphrase of 12 to 256 bytes without control characters"
    );
    Ok(())
}

fn seal(payload: &mut [u8], profile: &Profile, passphrase: &Secret, cost: u8) -> Result<Record> {
    let capacity = payload.len();
    let mut recipient = scrypt::Recipient::new(recipient_secret(passphrase));
    recipient.set_work_factor(cost);
    let encryptor = Encryptor::with_recipients(std::iter::once(&recipient as &dyn Recipient))?;
    let mut writer = encryptor.wrap_output(payload)?;
    // Write directly to age so there is no intermediate plaintext JSON string.
    serde_json::to_writer(&mut writer, profile)
        .map_err(|_| anyhow!("Could not encode the profile into its bounded vault slot"))?;
    let remaining = writer
        .finish()
        .context("Profile exceeds the vault slot")?
        .len();
    Ok(Record {
        generation: profile.generation,
        length: capacity - remaining,
    })
}

fn envelope(payload: &[u8]) -> Result<Decryptor<&[u8]>> {
    // Limit parsing of unauthenticated headers. A single scrypt stanza, MAC
    // and nonce fit in one sector. Require room for the final authentication tag.
    let prefix = &payload[..payload.len().min(SECTOR)];
    let mut lines = prefix.splitn(5, |&b| b == b'\n');
    let stanza = lines
        .nth(1)
        .and_then(|line| line.strip_prefix(b"-> scrypt "))
        .context("Missing age passphrase stanza")?;
    let cost = stanza
        .get(22..)
        .and_then(|tail| tail.strip_prefix(b" "))
        .and_then(|cost| std::str::from_utf8(cost).ok())
        .and_then(|s| s.parse::<u8>().ok())
        .context("Invalid age work factor")?;
    ensure!((1..=LOG_N).contains(&cost), "Unsupported age work factor");
    ensure!(
        lines.next().is_some_and(|body| body.len() == 43)
            && lines
                .next()
                .is_some_and(|mac| mac.starts_with(b"--- ") && mac.len() == 47)
            && lines.next().is_some_and(|tail| tail.len() >= 16 + 16),
        "Truncated age message"
    );
    let decryptor = Decryptor::new_buffered(payload).map_err(|_| anyhow!("Invalid age message"))?;
    ensure!(decryptor.is_scrypt(), "Expected an age passphrase message");
    Ok(decryptor)
}

fn open(payload: &[u8], record: Record, passphrase: &Secret) -> Result<Profile> {
    let decryptor = envelope(payload)?;
    let mut key = scrypt::Identity::new(recipient_secret(passphrase));
    key.set_max_work_factor(LOG_N);
    let mut reader = decryptor
        .decrypt(std::iter::once(&key as &dyn Identity))
        .map_err(|_| anyhow!("Cannot unlock the profile with this passphrase"))?;
    let mut plaintext = Zeroizing::new(Vec::with_capacity(payload.len()));
    // Authenticate every chunk, including the final one, before JSON parsing.
    reader
        .read_to_end(&mut plaintext)
        .map_err(|_| anyhow!("Damaged encrypted profile"))?;
    let profile: Profile =
        serde_json::from_slice(&plaintext).map_err(|_| anyhow!("Invalid profile format"))?;
    ensure!(
        profile.generation == record.generation,
        "Vault generation mismatch"
    );
    profile.validate()?;
    Ok(profile)
}

/// Check the shape of a freshly prepared partition without access to secrets.
/// This catches accidental plaintext and unrelated data at the writer boundary.
/// Only [`unlock`] authenticates the contents.
pub fn check_image(image: &[u8]) -> Result<()> {
    ensure!(
        image.len() == VAULT_BYTES as usize,
        "Wrong vault partition size"
    );
    let record =
        Record::parse(image[..SECTOR].try_into()?, 0)?.context("Missing initial vault record")?;
    ensure!(record.generation == 1, "Expected a new vault");
    let (ciphertext, unused) = image[SECTOR..].split_at(record.length);
    envelope(ciphertext)?;
    ensure!(
        unused.iter().all(|&b| b == 0),
        "Nonempty vault padding or second slot"
    );
    Ok(())
}

/// Prepare a whole partition and verify that the new profile unlocks before
/// handing its encrypted bytes to a media writer.
pub fn create(profile: &Profile, passphrase: &Secret) -> Result<Vec<u8>> {
    validate_passphrase(passphrase)?;
    profile.validate()?;
    ensure!(
        profile.generation == 1,
        "A new vault must start at generation 1"
    );
    let mut image = vec![0; VAULT_BYTES as usize];
    let record = seal(&mut image[SECTOR..SLOT], profile, passphrase, LOG_N)?;
    image[..SECTOR].copy_from_slice(&record.header(COMMITTED));
    let recovered = unlock(&mut Cursor::new(&image), passphrase)?;
    ensure!(recovered.id == profile.id, "Vault round trip failed");
    Ok(image)
}

fn read_header(source: &mut (impl Read + Seek), offset: u64) -> Result<[u8; SECTOR]> {
    let mut header = [0; SECTOR];
    source.seek(SeekFrom::Start(offset))?;
    source.read_exact(&mut header)?;
    Ok(header)
}

fn latest(source: &mut (impl Read + Seek)) -> Result<Record> {
    ensure!(
        source.seek(SeekFrom::End(0))? == VAULT_BYTES,
        "Wrong vault partition size"
    );
    let a = Record::parse(&read_header(source, 0)?, 0)?;
    let b = Record::parse(&read_header(source, SLOT as u64)?, SLOT as u64)?;
    match (a, b) {
        (Some(a), Some(b)) => {
            ensure!(
                a.generation.abs_diff(b.generation) == 1,
                "Inconsistent vault generations"
            );
            Ok(if a.generation > b.generation { a } else { b })
        }
        (Some(record), None) | (None, Some(record)) => Ok(record),
        (None, None) => Err(anyhow!("No committed vault profile")),
    }
}

/// Read the newest committed profile from a partition or an exact-size file.
/// A wrong passphrase or authentication error never triggers an older retry.
pub fn unlock<R: Read + Seek>(source: &mut R, passphrase: &Secret) -> Result<Profile> {
    validate_passphrase(passphrase)?;
    let record = latest(source)?;
    let mut payload = vec![0; record.length];
    source.seek(SeekFrom::Start(record.offset() + SECTOR as u64))?;
    source.read_exact(&mut payload)?;
    open(&payload, record, passphrase)
}

fn same_credentials(a: &Credential, b: &Credential) -> bool {
    match (a, b) {
        (Credential::Token { token: a }, Credential::Token { token: b }) => {
            a.expose() == b.expose()
        }
        (
            Credential::App {
                client_id: a,
                installation_id: x,
                private_key: k,
            },
            Credential::App {
                client_id: b,
                installation_id: y,
                private_key: l,
            },
        ) => a == b && x == y && k.expose() == l.expose(),
        _ => false,
    }
}

fn network(wifi: &Wifi) -> (&str, &str) {
    (&wifi.ssid, wifi.password.expose())
}

fn next_generation(previous: &Profile, profile: &Profile) -> Result<u64> {
    ensure!(
        previous.generation == profile.generation && previous.id == profile.id,
        "Stale profile or wrong USB"
    );
    ensure!(
        previous.version == profile.version
            && previous.scope == profile.scope
            && same_credentials(&previous.credential, &profile.credential)
            && previous.wifi.as_ref().map(network) == profile.wifi.as_ref().map(network)
            && previous.download_token.as_ref().map(Secret::expose)
                == profile.download_token.as_ref().map(Secret::expose),
        "Changing scope, release or credentials requires a freshly prepared USB"
    );
    previous
        .generation
        .checked_add(1)
        .context("Vault generation exhausted")
}

fn persist_header<T: Read + Write + Seek>(
    target: &mut T,
    offset: u64,
    header: &[u8; SECTOR],
    sync: &mut impl FnMut(&mut T) -> io::Result<()>,
) -> Result<()> {
    target.seek(SeekFrom::Start(offset))?;
    target.write_all(header)?;
    sync(target)?;
    ensure!(
        read_header(target, offset)? == *header,
        "Vault header readback mismatch"
    );
    Ok(())
}

fn update<T: Read + Write + Seek>(
    target: &mut T,
    profile: &Profile,
    passphrase: &Secret,
    cost: u8,
    mut sync: impl FnMut(&mut T) -> io::Result<()>,
) -> Result<u64> {
    profile.validate()?;
    let previous = unlock(target, passphrase)?;
    let mut next = profile.clone();
    next.generation = next_generation(&previous, profile)?;
    let mut payload = vec![0; SLOT - SECTOR];
    let record = seal(&mut payload, &next, passphrase, cost)?;
    let offset = record.offset();

    // Invalidate only the older slot. Each transition to or from a committed
    // record changes just one byte within a complete, aligned sector write.
    let mut inactive = read_header(target, offset)?;
    if inactive[0] != 0 {
        inactive[0] = 0;
        persist_header(target, offset, &inactive, &mut sync)?;
    }
    let staged = record.header(0);
    target.seek(SeekFrom::Start(offset))?;
    target.write_all(&staged)?;
    target.write_all(&payload)?;
    sync(target)?;

    ensure!(
        read_header(target, offset)? == staged,
        "Staged vault header mismatch"
    );
    let mut readback = vec![0; payload.len()];
    target.read_exact(&mut readback)?;
    ensure!(readback == payload, "Staged ciphertext or padding mismatch");
    open(&readback[..record.length], record, passphrase)?;

    let committed = record.header(COMMITTED);
    if let Err(error) = persist_header(target, offset, &committed, &mut sync) {
        persist_header(target, offset, &staged, &mut sync)
            .context("Commit and rollback failed, saved state is uncertain")?;
        return Err(error.context("Vault commit rolled back"));
    }
    Ok(next.generation)
}

/// Persist settings or history to an exclusively held profile partition.
/// The caller must replace `profile.generation` with the returned value on success.
/// Reprovision the whole partition with [`create`] when rotating credentials.
pub fn save(target: &mut File, profile: &Profile, passphrase: &Secret) -> Result<u64> {
    update(target, profile, passphrase, LOG_N, |file| file.sync_all())
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;

#[cfg(test)]
mod tests;
