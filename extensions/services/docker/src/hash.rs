//! Telling one plan from another.

use sha2::{Digest, Sha256};

/// Parts that cannot run into each other.
#[derive(Default)]
pub struct Hash(Sha256);

impl Hash {
    pub fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    pub fn end(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
