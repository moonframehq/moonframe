//! Transparent chunking for credential stores with a small per-entry blob limit
//! (Windows Credential Manager limits each generic credential blob to 2,560 bytes,
//! which large OAuth token records can exceed).
use {
    super::KeychainError,
    secrecy::{ExposeSecret, SecretString},
};

pub(super) const MAX_CHUNK_BYTES: usize = 2400;
const MANIFEST_PREFIX: &[u8] = b"moonmail-chunks:v1:";
const MAX_CHUNKS: usize = 64;

pub(super) trait RawStore {
    fn read(&self, target: &str) -> Result<Option<Vec<u8>>, KeychainError>;
    fn write(&self, target: &str, bytes: &[u8]) -> Result<(), KeychainError>;
    fn remove(&self, target: &str) -> Result<(), KeychainError>;
}

fn chunk_target(base: &str, index: usize) -> String {
    format!("{base}#{index}")
}

fn parse_manifest(bytes: &[u8]) -> Option<Result<usize, KeychainError>> {
    let rest = bytes.strip_prefix(MANIFEST_PREFIX)?;
    let parsed = std::str::from_utf8(rest)
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|&count| (1..=MAX_CHUNKS).contains(&count));
    Some(parsed.ok_or(KeychainError::CorruptChunk))
}

fn existing_chunks(store: &impl RawStore, base: &str) -> Result<usize, KeychainError> {
    let Some(bytes) = store.read(base)? else {
        return Ok(0);
    };
    match parse_manifest(&bytes) {
        Some(Ok(count)) => Ok(count),
        Some(Err(_)) | None => Ok(0),
    }
}

pub(super) fn load(
    store: &impl RawStore,
    base: &str,
) -> Result<Option<SecretString>, KeychainError> {
    let Some(primary) = store.read(base)? else {
        return Ok(None);
    };
    let bytes = match parse_manifest(&primary) {
        None => primary,
        Some(count) => {
            let count = count?;
            let mut combined = Vec::with_capacity(count * MAX_CHUNK_BYTES);
            for index in 0..count {
                let part = store
                    .read(&chunk_target(base, index))?
                    .ok_or(KeychainError::CorruptChunk)?;
                combined.extend_from_slice(&part);
            }
            combined
        },
    };
    Ok(Some(String::from_utf8(bytes)?.into()))
}

pub(super) fn save(
    store: &impl RawStore,
    base: &str,
    secret: &SecretString,
) -> Result<(), KeychainError> {
    let previous = existing_chunks(store, base)?;
    let bytes = secret.expose_secret().as_bytes();
    let new_count = if bytes.len() <= MAX_CHUNK_BYTES && !bytes.starts_with(MANIFEST_PREFIX) {
        store.write(base, bytes)?;
        0
    } else {
        let chunks: Vec<&[u8]> = bytes.chunks(MAX_CHUNK_BYTES).collect();
        if chunks.is_empty() || chunks.len() > MAX_CHUNKS {
            return Err(KeychainError::CorruptChunk);
        }
        for (index, chunk) in chunks.iter().enumerate() {
            store.write(&chunk_target(base, index), chunk)?;
        }
        let manifest = format!(
            "{}{}",
            String::from_utf8_lossy(MANIFEST_PREFIX),
            chunks.len()
        );
        store.write(base, manifest.as_bytes())?;
        chunks.len()
    };
    for index in new_count..previous {
        let _ = store.remove(&chunk_target(base, index));
    }
    Ok(())
}

pub(super) fn delete(store: &impl RawStore, base: &str) -> Result<(), KeychainError> {
    let previous = existing_chunks(store, base)?;
    store.remove(base)?;
    for index in 0..previous {
        store.remove(&chunk_target(base, index))?;
    }
    Ok(())
}
