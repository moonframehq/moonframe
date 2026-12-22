//! A Luau component a mod draws from source text (`ui.luau`): a mod chunk
//! returning `mod { init, update, view }`, run on a worker thread under
//! tighter budgets than an installed mod (see [`crate::luau_mount`]).

use {super::*, std::sync::Arc};

/// A component given as text. It runs only when the mod vouches for it
/// (`trusted`) or approved its hash before; otherwise it shows as code with
/// a Run button.
#[derive(Clone, Debug, PartialEq)]
pub struct LuauMount {
    pub look: Look,
    /// Kept by the mod and `id`, like a terminal: a new `source` there
    /// starts it over.
    pub id: String,
    pub source: Arc<str>,
    /// The SHA-256 of `source`, in hex: what an approval is kept by.
    pub hash: String,
    /// Whether it runs without asking: `trusted`, or its hash is among the
    /// mod's `approved`.
    pub runs: bool,
    /// Sent to the mod, with `hash` added, when the person presses Run.
    pub run: Option<Data>,
    /// Sent to the mod, with `data` added, each time the component sends
    /// to its `parent`. Without it, what the component sends is dropped.
    pub send: Option<Data>,
}

/// The hash approvals are kept by: SHA-256 of the source, in hex.
pub fn source_hash(source: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
