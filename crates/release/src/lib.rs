//! Authenticate the exact release bytes before exposing any component paths or sizes.
mod github;
mod storage;

pub use github::is_network_error;

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use ed25519_dalek::{Signature, VerifyingKey};
use runfob_core::VERSION;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::ops::Deref;

const INDEX: &str = "release.json";
const SIGNATURE: &str = "release.json.sig";
const MAX_INDEX: u64 = 64 * 1024;
const IDS: [&str; 7] = ["efi", "host", "worker", "node", "python", "rust", "native"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub version: String,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub id: String,
    pub version: String,
    pub bytes: u64,
    pub filename: String,
    pub sha256: String,
    pub label: String,
}

/// The verified document is readable through a shared reference. It cannot
/// be replaced or edited between signature verification and installation.
#[derive(Debug, Clone)]
pub struct Release(Verified);

#[derive(Debug, Clone)]
pub struct Verified {
    pub manifest: Manifest,
    pub json: Vec<u8>,
    pub signature: Vec<u8>,
}

impl Deref for Release {
    type Target = Verified;
    fn deref(&self) -> &Verified {
        &self.0
    }
}

fn filename(id: &str) -> String {
    if id == "efi" {
        "efi.img".into()
    } else {
        format!("{id}.squashfs")
    }
}

fn public_key() -> Result<[u8; 32]> {
    let mut key = [0; 32];
    hex::decode_to_slice(include_str!("../../../signing/public.hex").trim(), &mut key)
        .context("invalid embedded release key")?;
    Ok(key)
}

impl Release {
    /// Check the detached Ed25519 signature with the key embedded at build time.
    pub fn verify(json: &[u8], signature: &[u8]) -> Result<Self> {
        Self::verify_with_key(json, signature, &public_key()?)
    }

    /// The caller must supply a trusted verification key independent of the media.
    /// Setup and boot use `verify` to pin runfob's key.
    pub fn verify_with_key(json: &[u8], signature: &[u8], key: &[u8; 32]) -> Result<Self> {
        ensure!(
            json.len() as u64 <= MAX_INDEX,
            "release manifest exceeds 64 KiB"
        );
        let key = VerifyingKey::from_bytes(key).context("invalid release public key")?;
        let sig =
            Signature::from_slice(signature).context("expected a 64-byte release signature")?;
        key.verify_strict(json, &sig)
            .context("release signature did not verify")?;
        let manifest: Manifest =
            serde_json::from_slice(json).context("invalid release manifest")?;
        // Serde also accepts positional arrays for structs. Check the wire
        // shape separately so we preserve its duplicate-field checks above.
        let shape: Value = serde_json::from_slice(json)?;
        ensure!(
            shape
                .get("components")
                .and_then(Value::as_array)
                .is_some_and(|items| items.iter().all(Value::is_object)),
            "expected named fields in the release manifest and each component"
        );
        manifest.validate()?;
        Ok(Self(Verified {
            manifest,
            json: json.to_vec(),
            signature: signature.to_vec(),
        }))
    }

    pub fn component(&self, id: &str) -> Result<&Component> {
        self.manifest
            .components
            .iter()
            .find(|c| c.id == id)
            .context("unknown release component")
    }
}

impl Manifest {
    fn validate(&self) -> Result<()> {
        ensure!(self.schema == 1, "unsupported release schema");
        ensure!(self.version == VERSION, "expected runfob {VERSION}");
        ensure!(
            self.components.len() == IDS.len(),
            "expected seven release components"
        );
        for id in IDS {
            let item = self
                .components
                .iter()
                .find(|c| c.id == id)
                .with_context(|| format!("missing release component {id}"))?;
            ensure!(
                item.filename == filename(id),
                "unexpected filename for {id}"
            );
            ensure!(
                (1..(2_u64 << 30)).contains(&item.bytes),
                "invalid size for {id}"
            );
            ensure!(
                item.sha256.len() == 64
                    && item
                        .sha256
                        .bytes()
                        .all(|c| matches!(c,b'0'..=b'9' | b'a'..=b'f')),
                "invalid SHA-256 for {id}"
            );
            ensure!(
                (1..=128).contains(&item.version.len())
                    && item.version.bytes().all(|c| c.is_ascii_graphic()),
                "invalid version for {id}"
            );
            ensure!(
                item.label.len() <= 100
                    && item
                        .label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.+".contains(&c)),
                "invalid label for {id}"
            );
        }
        Ok(())
    }
}
