//! Transparent, crash-safe chunking for credential stores with a small
//! per-entry blob limit (Windows Credential Manager limits each generic
//! credential blob to 2,560 bytes, which large OAuth token records can exceed).
//!
//! Writes use monotonically increasing generation numbers so a replacement
//! never overwrites chunks belonging to the currently active secret. Retired
//! generations stay recorded in the manifest until every stale chunk is
//! confirmed deleted, and `delete` clears the active pointer and removes all
//! chunks before deleting the manifest itself.
use {
    super::KeychainError,
    secrecy::{ExposeSecret, SecretString},
};

pub(super) const MAX_CHUNK_BYTES: usize = 2400;
const MANIFEST_ANY_PREFIX: &[u8] = b"moonmail-chunks:";
const MANIFEST_V1_PREFIX: &[u8] = b"moonmail-chunks:v1:";
const MANIFEST_V2_PREFIX: &[u8] = b"moonmail-chunks:v2:";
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
            for (idx, set) in self.retired.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&format!("{}:{}", set.generation, set.count));
            }
        }
        out.into_bytes()
    }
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
            let mut retired = Vec::new();
            if let Some(tail) = retired_part {
                if tail.is_empty() {
                    return None;
                }
                for item in tail.split(',') {
                    retired.push(parse_chunk_set(item, true)?);
                }
            }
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

fn remove_chunk_sets(
    store: &impl RawStore,
    base: &str,
    sets: &[ChunkSet],
) -> Result<(), KeychainError> {
    for set in sets {
        for index in 0..set.count {
            store.remove(&chunk_target(base, set.generation, index))?;
        }
    }
    Ok(())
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
    let bytes = secret.expose_secret().as_bytes();
    if previous.is_none()
        && bytes.len() <= MAX_CHUNK_BYTES
        && !bytes.starts_with(MANIFEST_ANY_PREFIX)
    {
        store.write(base, bytes)?;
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

    let generation = previous.as_ref().map_or(1, |manifest| {
        manifest.max_generation().saturating_add(1).max(1)
    });
    for (index, chunk) in chunks.iter().enumerate() {
        if let Err(error) = store.write(&chunk_target(base, generation, index), chunk) {
            for written in 0..index {
                let _ = store.remove(&chunk_target(base, generation, written));
            }
            return Err(error);
        }
    }

    let mut retired = Vec::new();
    if let Some(prev) = previous {
        for set in prev.retired {
            push_unique_set(&mut retired, set);
        }
        if let Some(active) = prev.active {
            push_unique_set(&mut retired, active);
        }
    }

    let active = ChunkSet {
        generation,
        count: chunks.len(),
    };
    let staged_manifest = Manifest {
        active: Some(active),
        retired: retired.clone(),
    };
    if let Err(error) = store.write(base, &staged_manifest.encode()) {
        for written in 0..chunks.len() {
            let _ = store.remove(&chunk_target(base, generation, written));
        }
        return Err(error);
    }

    if !retired.is_empty() {
        remove_chunk_sets(store, base, &retired)?;
        let clean_manifest = Manifest {
            active: Some(active),
            retired: Vec::new(),
        };
        store.write(base, &clean_manifest.encode())?;
    }
    Ok(())
}

pub(super) fn delete(store: &impl RawStore, base: &str) -> Result<(), KeychainError> {
    let Some(primary) = store.read(base)? else {
        return Ok(());
    };
    let manifest = match parse_manifest(&primary) {
        None => {
            store.remove(base)?;
            return Ok(());
        },
        Some(Err(_)) => {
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

    // Clear the active pointer first while keeping every chunk generation
    // recorded in the manifest so a partial failure cannot leave orphans behind.
    if manifest.active.is_some() {
        let deleting = Manifest {
            active: None,
            retired: to_remove.clone(),
        };
        store.write(base, &deleting.encode())?;
    }

    remove_chunk_sets(store, base, &to_remove)?;
    store.remove(base)?;
    Ok(())
}
