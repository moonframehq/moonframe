//! What an answer depends on, and the name it is kept under.

use sha2::{Digest as _, Sha256};

/// What a `GET` request asks for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Call<'a> {
    pub server: &'a str,
    pub revision: &'a str,
    /// The form of answer it takes (`Accept`): one address may have several.
    pub accept: &'a str,
    pub address: &'a str,
    pub generation: u64,
}

/// A hash of a [`Call`], as 64 hexadecimal digits: safe as a file's name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(String);

impl Key {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Call<'_> {
    pub fn key(&self) -> Key {
        Key(hash(&[
            "http-answer-2",
            self.server,
            self.revision,
            self.accept,
            self.address,
        ]))
    }
}

/// Each part goes in after its length, so no two lists of parts run together.
pub(crate) fn hash(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
