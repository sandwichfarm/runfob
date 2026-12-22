//! Deterministic test media. The fixture key is public test data and never
//! replaces the verification key embedded in setup or the live system.
use crate::{Component, IDS, Manifest, Release, filename};
use ed25519_dalek::{Signer, SigningKey};
use runfob_core::VERSION;
use sha2::{Digest, Sha256};

pub(crate) fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&[0x42; 32])
}

pub fn public_key() -> [u8; 32] {
    signing_key().verifying_key().to_bytes()
}

pub fn release(data: &[u8]) -> Release {
    release_with(|_| data.to_vec())
}

pub fn release_with(data: impl Fn(&str) -> Vec<u8>) -> Release {
    let components = IDS
        .into_iter()
        .map(|id| {
            let bytes = data(id);
            Component {
                id: id.into(),
                version: VERSION.into(),
                label: id.into(),
                filename: filename(id),
                bytes: bytes.len() as u64,
                sha256: hex::encode(Sha256::digest(&bytes)),
            }
        })
        .collect();
    let manifest = Manifest {
        schema: 1,
        version: VERSION.into(),
        components,
    };
    let json = serde_json::to_vec(&manifest).unwrap();
    let sig = signing_key().sign(&json).to_bytes();
    Release::verify_with_key(&json, &sig, &public_key()).unwrap()
}
