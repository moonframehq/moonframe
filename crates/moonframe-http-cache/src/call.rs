//! What an answer depends on, and the name it is kept under.

use sha2::{Digest as _, Sha256};

/// A `GET` request.
#[derive(Clone, Copy, Debug)]
pub struct Call<'a> {
    /// The server, by a name that stays its own. [`crate::Cache::forget`]
    /// takes the same.
    pub server: &'a str,
    /// Everything else an answer depends on besides its address: who is signed
    /// in, above all. Never a token itself: a keyed hash of it will do.
    pub revision: &'a str,
    /// The path and query, or the whole address.
    pub address: &'a str,
    /// [`crate::Cache::generation`] as the request was decided on, which may be
    /// well before a thread makes it: its answer is not stored if anything was
    /// forgotten since.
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
            "http-answer-1",
            self.server,
            self.revision,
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
