//! Secrets: making them, and telling whether a webhook was signed with one.

use {
    base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD},
    hmac::{Hmac, KeyInit as _, Mac as _},
    sha2::{Digest as _, Sha256},
};

pub fn random() -> Result<[u8; 32], String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("no random bytes: {error}"))?;
    Ok(bytes)
}

/// 256 random bits, in letters an address can hold.
pub fn token() -> Result<String, String> {
    Ok(URL_SAFE_NO_PAD.encode(random()?))
}

/// Whether `signature` is `body`'s HMAC-SHA-256 under `secret`, in hex, with
/// or without `sha256=` before it.
pub fn signed(secret: &str, body: &[u8], signature: &str) -> bool {
    let hex = signature.strip_prefix("sha256=").unwrap_or(signature);
    if secret.is_empty() || hex.len() != 64 || !hex.is_ascii() {
        return false;
    }
    let bytes: Option<Vec<u8>> = (0..32)
        .map(|at| u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).ok())
        .collect();
    let (Some(bytes), Ok(mut mac)) = (bytes, Hmac::<Sha256>::new_from_slice(secret.as_bytes()))
    else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&bytes).is_ok()
}

/// Whether two secrets are one, in a time that does not tell how alike they are.
pub fn same(a: &str, b: &str) -> bool {
    !b.is_empty() && Sha256::digest(a) == Sha256::digest(b)
}

/// A few letters that stand for `text`.
pub fn digest(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(&Sha256::digest(text)[..9])
}
