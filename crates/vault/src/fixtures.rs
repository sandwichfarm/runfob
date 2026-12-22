//! Non-secret media fixtures for downstream tests. No unlockable profile.
use super::{COMMITTED, Record, SECTOR, VAULT_BYTES};

/// A structurally valid new partition with a real age header and synthetic
/// zero-filled nonce and payload. It cannot authenticate or run a worker.
pub fn image() -> Vec<u8> {
    const HEADER: &[u8] = b"age-encryption.org/v1\n\
        -> scrypt wpffXpGbZOYBiYuiTGB37Q 18\n\
        5KMCjRk1N6iJUkRGqbPB9StgAdMveLHLUHrpztzkNkE\n\
        --- C5oX97kVufqd0qN3obK9dpQctJhajWPKEsLXzJuu8jI\n";
    let mut image = vec![0; VAULT_BYTES as usize];
    let record = Record {
        generation: 1,
        length: HEADER.len() + 16 + 512 + 16,
    };
    image[..SECTOR].copy_from_slice(&record.header(COMMITTED));
    image[SECTOR..SECTOR + HEADER.len()].copy_from_slice(HEADER);
    image
}
