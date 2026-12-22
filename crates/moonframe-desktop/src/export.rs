//! Standard representation export adapters for unprivileged/foreign consumers.
//!
//! A foreign consumer receives only a deliberately exported standard payload
//! (`media_type`, sanitized basename and bounded bytes) — never an `ObjectRef`,
//! filesystem path, shelf handle, internal representation or reusable grant.
use {
    crate::{
        BoundedReader, DescribePermit, Description, Error, Kind, MAX_BYTES, OperationId, ReadOnce,
        ResolvedObject, Shelf, ShelfItemId, valid_media_type,
    },
    std::{collections::BTreeMap, io::Read, sync::Arc},
};

const MAX_SUGGESTED_NAME: usize = 96;

/// Explicit allowlist of standard external media types safe to hand to
/// unprivileged foreign consumers (no vendor, private, executable or URI-list types).
const STANDARD_EXPORT_TYPES: &[&str] = &[
    // keep-sorted start
    "application/json",
    "application/pdf",
    "audio/flac",
    "audio/mpeg",
    "audio/ogg",
    "audio/wav",
    "image/jpeg",
    "image/png",
    "image/webp",
    "text/csv",
    "text/markdown",
    "text/plain",
    // keep-sorted end
];

/// Standard representation handed to an unprivileged external consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedPayload {
    pub media_type: String,
    pub suggested_name: String,
    pub bytes: Vec<u8>,
}

/// Convert an admitted object stream into one standard external representation.
pub trait ExportAdapter: Send + Sync {
    fn source_kind(&self) -> &Kind;
    fn source_representation(&self) -> &str;
    fn target_media_type(&self) -> &str;
    fn export(
        &self,
        description: &Description,
        reader: BoundedReader,
        max_bytes: usize,
    ) -> Result<ExportedPayload, Error>;
}

/// Strip directory segments, traversal components and unsafe characters so an
/// exported filename never leaks a path or creates a traversal hazard.
pub fn sanitize_name(label: &str, default_stem: &str, extension: Option<&str>) -> String {
    let tail = label.rsplit(['/', '\\']).next().unwrap_or_default();
    let trimmed = tail.trim().trim_start_matches('.');
    let cleaned: String = trimmed
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | '\0' | ':' | '*'))
        .map(|c| match c {
            '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    let stem = cleaned.trim().trim_matches('.');
    let stem = if stem.is_empty() || stem == "." || stem == ".." {
        default_stem
    } else {
        stem
    };
    let name = match extension {
        Some(ext) if !ext.is_empty() => {
            let suffix = format!(".{ext}");
            let base = stem
                .len()
                .checked_sub(suffix.len())
                .filter(|&split| {
                    split > 0
                        && stem.is_char_boundary(split)
                        && stem[split..].eq_ignore_ascii_case(&suffix)
                })
                .map_or(stem, |split| stem[..split].trim_end_matches('.'));
            let base = if base.is_empty() {
                default_stem
            } else {
                base
            };
            let max_base = MAX_SUGGESTED_NAME.saturating_sub(suffix.len()).max(1);
            let truncated = truncate_utf8(base, max_base).trim_end_matches('.');
            let truncated = if truncated.is_empty() {
                truncate_utf8(default_stem, max_base)
            } else {
                truncated
            };
            format!("{truncated}{suffix}")
        },
        _ => truncate_utf8(stem, MAX_SUGGESTED_NAME).to_owned(),
    };
    if name.is_empty() || name.contains("..") {
        match extension {
            Some(ext) if !ext.is_empty() => format!("{default_stem}.{ext}"),
            _ => default_stem.to_owned(),
        }
    } else {
        name
    }
}

fn truncate_utf8(value: &str, max_bytes: usize) -> &str {
    if value.len() <= max_bytes {
        return value;
    }
    let mut end = max_bytes;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

fn read_bounded(mut reader: BoundedReader, max_bytes: usize) -> Result<Vec<u8>, Error> {
    let limit = max_bytes.min(MAX_BYTES);
    let mut out = Vec::new();
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = reader.read(&mut chunk).map_err(|_| Error::Denied)?;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > limit {
            return Err(Error::TooLarge);
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}

/// Standard `audio/wav` export adapter. Verifies the RIFF/WAVE header and bounds.
pub struct WavExportAdapter {
    kind: Kind,
}

impl Default for WavExportAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl WavExportAdapter {
    pub fn new() -> Self {
        Self {
            kind: Kind::audio(),
        }
    }
}

impl ExportAdapter for WavExportAdapter {
    fn source_kind(&self) -> &Kind {
        &self.kind
    }

    fn source_representation(&self) -> &str {
        "audio/wav"
    }

    fn target_media_type(&self) -> &str {
        "audio/wav"
    }

    fn export(
        &self,
        description: &Description,
        reader: BoundedReader,
        max_bytes: usize,
    ) -> Result<ExportedPayload, Error> {
        let bytes = read_bounded(reader, max_bytes)?;
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err(Error::Invalid);
        }
        Ok(ExportedPayload {
            media_type: "audio/wav".into(),
            suggested_name: sanitize_name(&description.label, "audio", Some("wav")),
            bytes,
        })
    }
}

/// Standard `text/plain` export adapter. Verifies UTF-8 validity and bounds.
pub struct PlainTextExportAdapter {
    kind: Kind,
}

impl PlainTextExportAdapter {
    pub fn for_kind(kind: Kind) -> Self {
        Self { kind }
    }
}

impl Default for PlainTextExportAdapter {
    fn default() -> Self {
        Self { kind: Kind::text() }
    }
}

impl ExportAdapter for PlainTextExportAdapter {
    fn source_kind(&self) -> &Kind {
        &self.kind
    }

    fn source_representation(&self) -> &str {
        "text/plain"
    }

    fn target_media_type(&self) -> &str {
        "text/plain"
    }

    fn export(
        &self,
        description: &Description,
        reader: BoundedReader,
        max_bytes: usize,
    ) -> Result<ExportedPayload, Error> {
        let bytes = read_bounded(reader, max_bytes)?;
        if std::str::from_utf8(&bytes).is_err() {
            return Err(Error::Invalid);
        }
        Ok(ExportedPayload {
            media_type: "text/plain".into(),
            suggested_name: sanitize_name(&description.label, "export", Some("txt")),
            bytes,
        })
    }
}

type AdapterKey = (Kind, String, String);

/// Host-owned registry of explicit standard representation export adapters.
#[derive(Default)]
pub struct ExportRegistry {
    adapters: BTreeMap<AdapterKey, Arc<dyn ExportAdapter>>,
}

impl ExportRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry pre-populated with standard `audio/wav` and `text/plain` adapters.
    pub fn standard() -> Self {
        let mut registry = Self::new();
        let _ = registry.register(Arc::new(WavExportAdapter::new()));
        let _ = registry.register(Arc::new(PlainTextExportAdapter::default()));
        registry
    }

    pub fn register(&mut self, adapter: Arc<dyn ExportAdapter>) -> Result<(), Error> {
        let source_rep = adapter.source_representation();
        let target_type = adapter.target_media_type();
        if !valid_media_type(source_rep) || !is_standard_export_type(target_type) {
            return Err(Error::Invalid);
        }
        let key = (
            adapter.source_kind().clone(),
            source_rep.to_owned(),
            target_type.to_owned(),
        );
        if self.adapters.contains_key(&key) {
            return Err(Error::Conflict);
        }
        self.adapters.insert(key, adapter);
        Ok(())
    }

    /// Standard target media types deliberately exportable for this object.
    pub fn available(&self, kind: &Kind, representations: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for (adapter_kind, source_rep, target_type) in self.adapters.keys() {
            if adapter_kind == kind
                && representations.iter().any(|rep| rep == source_rep)
                && !out.contains(target_type)
            {
                out.push(target_type.clone());
            }
        }
        out.sort();
        out
    }

    /// Deliberately export one freshly resolved object into a standard external
    /// representation for an unprivileged consumer.
    pub fn export_for_foreign(
        &self,
        resolved: &ResolvedObject,
        target_media_type: &str,
        max_bytes: usize,
    ) -> Result<ExportedPayload, Error> {
        if max_bytes == 0 || max_bytes > MAX_BYTES || !is_standard_export_type(target_media_type) {
            return Err(Error::Invalid);
        }
        let live_desc = resolved
            .source
            .describe(&DescribePermit(resolved.object.clone()))?;
        let adapter = self
            .adapters
            .iter()
            .find_map(|((kind, source_rep, target), adapter)| {
                (kind == &resolved.object.kind
                    && target == target_media_type
                    && resolved
                        .description
                        .representations
                        .iter()
                        .any(|rep| rep == source_rep)
                    && live_desc
                        .representations
                        .iter()
                        .any(|rep| rep == source_rep))
                .then_some(adapter)
            })
            .ok_or(Error::Unsupported)?;

        let reader = resolved.source.open(ReadOnce {
            object: resolved.object.clone(),
            operation: OperationId::random(),
        })?;
        let payload = adapter.export(&live_desc, reader, max_bytes)?;
        // Re-check source description after reading so a source whose identity
        // or representation changed mid-read fails closed before returning bytes.
        let post_desc = resolved
            .source
            .describe(&DescribePermit(resolved.object.clone()))?;
        if !post_desc
            .representations
            .iter()
            .any(|rep| rep == adapter.source_representation())
        {
            return Err(Error::Stale);
        }
        if payload.media_type != target_media_type
            || payload.bytes.len() > max_bytes
            || !safe_suggested_name(&payload.suggested_name)
        {
            return Err(Error::Invalid);
        }
        Ok(payload)
    }

    /// Re-validate a staged shelf entry with its owner and export only the
    /// requested standard representation. Fails closed if the item is revoked,
    /// expired, relinked, removed or disconnected before or during the export.
    pub fn export_from_shelf(
        &self,
        shelf: &Shelf,
        id: &ShelfItemId,
        target_media_type: &str,
        max_bytes: usize,
    ) -> Result<ExportedPayload, Error> {
        let (resolved, token) = shelf.resolve_checked(id)?;
        let payload = self.export_for_foreign(&resolved, target_media_type, max_bytes)?;
        shelf.verify_unchanged(&token)?;
        Ok(payload)
    }
}

fn is_standard_export_type(media_type: &str) -> bool {
    STANDARD_EXPORT_TYPES.contains(&media_type)
}

fn safe_suggested_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SUGGESTED_NAME
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && !name.contains("..")
        && !name.chars().any(char::is_control)
}
