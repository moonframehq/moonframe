//! Transparent, crash-safe chunking for credential stores with a small
//! per-entry blob limit (Windows Credential Manager limits each generic
//! credential blob to 2,560 bytes, which large OAuth token records can exceed).
//!
//! Writes record each new generation in a write-ahead pending entry
//! (`{base}#pending`) before writing any chunk bytes, use monotonically
//! increasing generation IDs (`{base}#g{gen}#{idx}`) so replacements never
//! overwrite the active secret, and keep retired generations tracked in the
//! manifest until removed. Post-commit stale-chunk cleanup is best-effort so a
//! cleanup error never fails an already-committed `save`, while `delete`
//! clears the active pointer and propagates every chunk-removal error before
//! removing the tracking entries.
use {
    super::KeychainError,
    secrecy::{ExposeSecret, SecretString},
};

pub(super) const MAX_CHUNK_BYTES: usize = 2400;
const MANIFEST_ANY_PREFIX: &[u8] = b"moonmail-chunks:";
const MANIFEST_V1_PREFIX: &[u8] = b"moonmail-chunks:v1:";
const MANIFEST_V2_PREFIX: &[u8] = b"moonmail-chunks:v2:";
const PENDING_PREFIX: &[u8] = b"moonmail-pending:v1:";
const MAX_CHUNKS: usize = 64;

pub(super) trait RawStore {
    fn read(&self, target: &str) -> Result<Option<Vec<u8>>, KeychainError>;
    fn write(&self, target: &str, bytes: &[u8]) -> Result<(), KeychainError>;
    fn remove(&self, target: &str) -> Result<(), KeychainError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ChunkSet {
    /// Generation `0` represents legacy `v1` chunks (`{base}#{index}`);
    /// `v2` generations start at `1` (`{base}#g{generation}#{index}`).
    generation: u64,
    count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Manifest {
    active: Option<ChunkSet>,
    retired: Vec<ChunkSet>,
}

impl Manifest {
    fn max_generation(&self) -> u64 {
        self.active
            .into_iter()
            .chain(self.retired.iter().copied())
            .map(|set| set.generation)
            .max()
            .unwrap_or(0)
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = String::from("moonmail-chunks:v2:");
        match self.active {
            Some(set) => out.push_str(&format!("{}:{}", set.generation, set.count)),
            None => out.push_str("none"),
        }
        if !self.retired.is_empty() {
            out.push_str(";retired=");
            encode_set_list(&mut out, &self.retired);
        }
        out.into_bytes()
    }
}

fn encode_set_list(out: &mut String, sets: &[ChunkSet]) {
    for (idx, set) in sets.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!("{}:{}", set.generation, set.count));
    }
}

fn encode_pending(sets: &[ChunkSet]) -> Vec<u8> {
    let mut out = String::from("moonmail-pending:v1:");
    encode_set_list(&mut out, sets);
    out.into_bytes()
}

fn pending_target(base: &str) -> String {
    format!("{base}#pending")
}

fn chunk_target(base: &str, generation: u64, index: usize) -> String {
    if generation == 0 {
        format!("{base}#{index}")
    } else {
        format!("{base}#g{generation}#{index}")
    }
}

fn parse_chunk_set(token: &str, allow_zero_gen: bool) -> Option<ChunkSet> {
    let (gen_str, count_str) = token.split_once(':')?;
    let generation = gen_str.parse::<u64>().ok()?;
    if !allow_zero_gen && generation == 0 {
        return None;
    }
    let count = count_str.parse::<usize>().ok()?;
    (1..=MAX_CHUNKS)
        .contains(&count)
        .then_some(ChunkSet { generation, count })
}

fn parse_set_list(text: &str, allow_zero_gen: bool) -> Option<Vec<ChunkSet>> {
    if text.is_empty() {
        return None;
    }
    let mut sets = Vec::new();
    for item in text.split(',') {
        push_unique_set(&mut sets, parse_chunk_set(item, allow_zero_gen)?);
    }
    Some(sets)
}

fn parse_pending(bytes: &[u8]) -> Result<Vec<ChunkSet>, KeychainError> {
    let rest = bytes
        .strip_prefix(PENDING_PREFIX)
        .ok_or(KeychainError::CorruptChunk)?;
    std::str::from_utf8(rest)
        .ok()
        .and_then(|text| parse_set_list(text, true))
        .ok_or(KeychainError::CorruptChunk)
}

fn parse_manifest(bytes: &[u8]) -> Option<Result<Manifest, KeychainError>> {
    if let Some(rest) = bytes.strip_prefix(MANIFEST_V2_PREFIX) {
        let parsed = std::str::from_utf8(rest).ok().and_then(|text| {
            let (active_part, retired_part) = match text.split_once(";retired=") {
                Some((head, tail)) => (head, Some(tail)),
                None => (text, None),
            };
            let active = if active_part == "none" {
                None
            } else {
                Some(parse_chunk_set(active_part, false)?)
            };
            let retired = match retired_part {
                Some(tail) => parse_set_list(tail, true)?,
                None => Vec::new(),
            };
            Some(Manifest { active, retired })
        });
        return Some(parsed.ok_or(KeychainError::CorruptChunk));
    }
    if let Some(rest) = bytes.strip_prefix(MANIFEST_V1_PREFIX) {
        let parsed = std::str::from_utf8(rest)
            .ok()
            .and_then(|text| text.parse::<usize>().ok())
            .filter(|&count| (1..=MAX_CHUNKS).contains(&count))
            .map(|count| Manifest {
                active: Some(ChunkSet {
                    generation: 0,
                    count,
                }),
                retired: Vec::new(),
            });
        return Some(parsed.ok_or(KeychainError::CorruptChunk));
    }
    None
}

fn push_unique_set(target: &mut Vec<ChunkSet>, set: ChunkSet) {
    if !target.contains(&set) {
        target.push(set);
    }
}

fn read_pending(store: &impl RawStore, base: &str) -> Result<Vec<ChunkSet>, KeychainError> {
    let Some(bytes) = store.read(&pending_target(base))? else {
        return Ok(Vec::new());
    };
    parse_pending(&bytes)
}

fn remove_chunk_set(store: &impl RawStore, base: &str, set: ChunkSet) -> Result<(), KeychainError> {
    for index in 0..set.count {
        store.remove(&chunk_target(base, set.generation, index))?;
    }
    Ok(())
}

fn remove_chunk_sets_strict(
    store: &impl RawStore,
    base: &str,
    sets: &[ChunkSet],
) -> Result<(), KeychainError> {
    for &set in sets {
        remove_chunk_set(store, base, set)?;
    }
    Ok(())
}

/// Remove retired chunk sets on a best-effort basis, returning any sets that
/// could not be fully deleted so they remain tracked in the manifest.
fn remove_chunk_sets_best_effort(
    store: &impl RawStore,
    base: &str,
    sets: &[ChunkSet],
) -> Vec<ChunkSet> {
    let mut remaining = Vec::new();
    for &set in sets {
        let mut set_failed = false;
        for index in 0..set.count {
            if store
                .remove(&chunk_target(base, set.generation, index))
                .is_err()
            {
                set_failed = true;
            }
        }
        if set_failed {
            remaining.push(set);
        }
    }
    remaining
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
        Some(manifest) => {
            let manifest = manifest?;
            let Some(active) = manifest.active else {
                return Ok(None);
            };
            let mut combined = Vec::with_capacity(active.count * MAX_CHUNK_BYTES);
            for index in 0..active.count {
                let part = store
                    .read(&chunk_target(base, active.generation, index))?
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
    let previous = match store.read(base)? {
        Some(bytes) => match parse_manifest(&bytes) {
            Some(Ok(manifest)) => Some(manifest),
            Some(Err(error)) => return Err(error),
            None => None,
        },
        None => None,
    };
    let pending = read_pending(store, base)?;
    let bytes = secret.expose_secret().as_bytes();
    if previous.is_none()
        && bytes.len() <= MAX_CHUNK_BYTES
        && !bytes.starts_with(MANIFEST_ANY_PREFIX)
    {
        store.write(base, bytes)?;
        if !pending.is_empty() {
            let remaining = remove_chunk_sets_best_effort(store, base, &pending);
            if remaining.is_empty() {
                let _ = store.remove(&pending_target(base));
            } else {
                let _ = store.write(&pending_target(base), &encode_pending(&remaining));
            }
        }
        return Ok(());
    }

    let chunks: Vec<&[u8]> = if bytes.is_empty() {
        vec![&[]]
    } else {
        bytes.chunks(MAX_CHUNK_BYTES).collect()
    };
    if chunks.len() > MAX_CHUNKS {
        return Err(KeychainError::CorruptChunk);
    }

    let max_prev_gen = previous.as_ref().map_or(0, Manifest::max_generation);
    let max_pending_gen = pending.iter().map(|set| set.generation).max().unwrap_or(0);
    let generation = max_prev_gen.max(max_pending_gen).saturating_add(1).max(1);
    let active = ChunkSet {
        generation,
        count: chunks.len(),
    };

    // Record the new generation in `{base}#pending` BEFORE writing any chunk
    // bytes so a crash or failed rollback never leaves untracked secret pieces.
    let mut staged_pending = Vec::new();
    for &set in &pending {
        if previous.as_ref().and_then(|m| m.active) != Some(set) {
            push_unique_set(&mut staged_pending, set);
        }
    }
    push_unique_set(&mut staged_pending, active);
    let pending_key = pending_target(base);
    store.write(&pending_key, &encode_pending(&staged_pending))?;

    for (index, chunk) in chunks.iter().enumerate() {
        if let Err(error) = store.write(&chunk_target(base, generation, index), chunk) {
            let mut rollback_ok = true;
            for written in 0..index {
                if store
                    .remove(&chunk_target(base, generation, written))
                    .is_err()
                {
                    rollback_ok = false;
                }
            }
            if rollback_ok {
                staged_pending.retain(|set| *set != active);
                if staged_pending.is_empty() {
                    let _ = store.remove(&pending_key);
                } else {
                    let _ = store.write(&pending_key, &encode_pending(&staged_pending));
                }
            }
            return Err(error);
        }
    }

    let mut retired = Vec::new();
    if let Some(prev) = previous {
        for set in prev.retired {
            push_unique_set(&mut retired, set);
        }
        if let Some(prev_active) = prev.active {
            push_unique_set(&mut retired, prev_active);
        }
    }
    for &set in &staged_pending {
        if set != active {
            push_unique_set(&mut retired, set);
        }
    }

    let committed_manifest = Manifest {
        active: Some(active),
        retired: retired.clone(),
    };
    if let Err(error) = store.write(base, &committed_manifest.encode()) {
        let mut rollback_ok = true;
        for written in 0..chunks.len() {
            if store
                .remove(&chunk_target(base, generation, written))
                .is_err()
            {
                rollback_ok = false;
            }
        }
        if rollback_ok {
            staged_pending.retain(|set| *set != active);
            if staged_pending.is_empty() {
                let _ = store.remove(&pending_key);
            } else {
                let _ = store.write(&pending_key, &encode_pending(&staged_pending));
            }
        }
        return Err(error);
    }

    // The new secret is now durably committed in `base`. Perform post-commit
    // cleanup on a best-effort basis so a stale-chunk removal error never
    // aborts an OAuth refresh or strands the account; any uncleaned sets remain
    // recorded in `base`'s retired list for the next `save` or `delete`.
    let _ = store.remove(&pending_key);
    if !retired.is_empty() {
        let still_retired = remove_chunk_sets_best_effort(store, base, &retired);
        if still_retired.len() < retired.len() {
            let updated_manifest = Manifest {
                active: Some(active),
                retired: still_retired,
            };
            let _ = store.write(base, &updated_manifest.encode());
        }
    }
    Ok(())
}

pub(super) fn delete(store: &impl RawStore, base: &str) -> Result<(), KeychainError> {
    let primary = store.read(base)?;
    let pending_key = pending_target(base);
    let pending = match store.read(&pending_key)? {
        Some(bytes) => match parse_pending(&bytes) {
            Ok(sets) => Some(sets),
            Err(_) => Some(Vec::new()),
        },
        None => None,
    };

    let Some(primary) = primary else {
        if let Some(sets) = pending {
            remove_chunk_sets_strict(store, base, &sets)?;
            store.remove(&pending_key)?;
        }
        return Ok(());
    };

    let manifest = match parse_manifest(&primary) {
        None | Some(Err(_)) => {
            if let Some(sets) = pending {
                remove_chunk_sets_strict(store, base, &sets)?;
                store.remove(&pending_key)?;
            }
            store.remove(base)?;
            return Ok(());
        },
        Some(Ok(manifest)) => manifest,
    };

    let mut to_remove = Vec::new();
    for set in manifest.retired {
        push_unique_set(&mut to_remove, set);
    }
    if let Some(active) = manifest.active {
        push_unique_set(&mut to_remove, active);
    }
    if let Some(sets) = &pending {
        for &set in sets {
            push_unique_set(&mut to_remove, set);
        }
    }

    // Clear the active pointer first while keeping every known chunk generation
    // (active, retired, and pending) recorded in `base` so any partial failure
    // can be retried cleanly without leaving secret fragments behind.
    if manifest.active.is_some() || pending.is_some() {
        let deleting = Manifest {
            active: None,
            retired: to_remove.clone(),
        };
        store.write(base, &deleting.encode())?;
    }

    remove_chunk_sets_strict(store, base, &to_remove)?;
    if pending.is_some() {
        store.remove(&pending_key)?;
    }
    store.remove(base)?;
    Ok(())
}
