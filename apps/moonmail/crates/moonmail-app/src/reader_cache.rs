//! Bounded in-memory LRU cache of prepared reader payloads for instant
//! neighbor navigation (`J`/`K`/`Up`/`Down`) and back-and-forth revisits.

use {
    crate::{
        fonts::ReaderFont,
        reader_backend::{NativePages, Renderer},
        reader_message::ReaderMessage,
        reader_resources::ReaderLinks,
    },
    moonmail_core::{MailDetail, MessageId},
    std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    },
};

/// Maximum cached messages (8 neighbor window plus recently visited rows).
pub(crate) const MAX_ENTRIES: usize = 16;
/// Maximum total estimated bytes held in the reader prefetch cache.
pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Never let a single oversized message flush the entire neighbor cache.
const MAX_SINGLE_ENTRY_BYTES: usize = MAX_BYTES / 2;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ReaderCacheKey {
    pub id: MessageId,
    pub renderer: Renderer,
    pub font_family: String,
    pub font_size: u16,
    pub search_terms: Vec<String>,
}

impl ReaderCacheKey {
    pub(crate) fn new(
        id: MessageId,
        renderer: Renderer,
        font: &ReaderFont,
        search_terms: Vec<String>,
    ) -> Self {
        Self {
            id,
            renderer,
            font_family: font.family.clone(),
            font_size: font.size,
            search_terms,
        }
    }
}

#[derive(Clone)]
pub(crate) enum CachedDocument {
    Native(NativePages),
    Webkit {
        style: Arc<str>,
        plain: Arc<str>,
        rich: Option<Arc<str>>,
    },
}

#[derive(Clone)]
pub(crate) struct CachedMessage {
    pub detail: MailDetail,
    pub links: ReaderLinks,
    pub original: Option<Arc<[u8]>>,
    pub inspection: Result<ReaderMessage, String>,
    pub document: CachedDocument,
    pub bytes: usize,
}

impl CachedMessage {
    pub(crate) fn estimate_bytes(
        detail: &MailDetail,
        original: Option<&Arc<[u8]>>,
        inspection: &Result<ReaderMessage, String>,
        document: &CachedDocument,
    ) -> usize {
        let mut total = detail.text.len() + detail.html.as_ref().map_or(0, String::len);
        if let Some(raw) = original {
            total = total.saturating_add(raw.len());
        }
        if let Ok(message) = inspection {
            for value in message.images.resources.values() {
                total = total.saturating_add(value.len());
            }
            for attached in &message.attached {
                total = total
                    .saturating_add(attached.text.len())
                    .saturating_add(attached.html.as_ref().map_or(0, String::len));
            }
        }
        match document {
            CachedDocument::Native(pages) => {
                total = total.saturating_add(pages.estimated_bytes());
            },
            CachedDocument::Webkit { style, plain, rich } => {
                total = total
                    .saturating_add(style.len())
                    .saturating_add(plain.len())
                    .saturating_add(rich.as_ref().map_or(0, |html| html.len()));
            },
        }
        total.max(1024)
    }
}

struct Inner {
    epoch: u64,
    total_bytes: usize,
    entries: VecDeque<(ReaderCacheKey, CachedMessage)>,
}

/// Thread-safe bounded LRU cache shared between `provider:mail`,
/// `moonmail-reader`, and `moonmail-reader-prefetch`.
#[derive(Clone)]
pub(crate) struct ReaderCache {
    inner: Arc<Mutex<Inner>>,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for ReaderCache {
    fn default() -> Self {
        Self::with_limits(MAX_ENTRIES, MAX_BYTES)
    }
}

impl ReaderCache {
    pub(crate) fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                epoch: 1,
                total_bytes: 0,
                entries: VecDeque::with_capacity(max_entries),
            })),
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1024),
        }
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .epoch
    }

    pub(crate) fn contains(&self, key: &ReaderCacheKey) -> bool {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.entries.iter().any(|(k, _)| k == key)
    }

    pub(crate) fn get(&self, key: &ReaderCacheKey) -> Option<CachedMessage> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pos = guard.entries.iter().position(|(k, _)| k == key)?;
        let entry = guard.entries.remove(pos)?;
        let cloned = entry.1.clone();
        guard.entries.push_back(entry);
        Some(cloned)
    }

    /// Insert `value` only if the cache has not been invalidated since `epoch`.
    pub(crate) fn insert_if_epoch(
        &self,
        epoch: u64,
        key: ReaderCacheKey,
        value: CachedMessage,
    ) -> bool {
        let single_cap = (self.max_bytes / 2).clamp(1024, MAX_SINGLE_ENTRY_BYTES);
        if value.bytes > single_cap {
            return false;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.epoch != epoch {
            return false;
        }
        if let Some(pos) = guard.entries.iter().position(|(k, _)| k == &key)
            && let Some((_, old)) = guard.entries.remove(pos)
        {
            guard.total_bytes = guard.total_bytes.saturating_sub(old.bytes);
        }
        while guard.entries.len() >= self.max_entries
            || (guard.total_bytes.saturating_add(value.bytes) > self.max_bytes
                && !guard.entries.is_empty())
        {
            if let Some((_, evicted)) = guard.entries.pop_front() {
                guard.total_bytes = guard.total_bytes.saturating_sub(evicted.bytes);
            }
        }
        guard.total_bytes = guard.total_bytes.saturating_add(value.bytes);
        guard.entries.push_back((key, value));
        true
    }

    #[cfg(test)]
    pub(crate) fn invalidate_message(&self, id: MessageId) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut kept = VecDeque::with_capacity(guard.entries.len());
        let mut bytes = 0usize;
        for (key, value) in guard.entries.drain(..) {
            if key.id != id {
                bytes = bytes.saturating_add(value.bytes);
                kept.push_back((key, value));
            }
        }
        guard.entries = kept;
        guard.total_bytes = bytes;
    }

    pub(crate) fn invalidate_all(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.epoch = guard.epoch.wrapping_add(1);
        guard.entries.clear();
        guard.total_bytes = 0;
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries
            .len()
    }

    #[cfg(test)]
    pub(crate) fn total_bytes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .total_bytes
    }
}

/// Choose up to `max_neighbors` adjacent row IDs around `index`, prioritizing
/// the closest rows in both directions (`+1, -1, +2, -2, ...`).
pub(crate) fn neighbor_ids(
    rows: &[moonmail_core::MailSummary],
    index: usize,
    max_neighbors: usize,
) -> Vec<MessageId> {
    let mut out = Vec::with_capacity(max_neighbors);
    let mut step = 1usize;
    while out.len() < max_neighbors {
        let mut added = false;
        if let Some(next) = index.checked_add(step).and_then(|i| rows.get(i)) {
            out.push(next.id);
            added = true;
            if out.len() == max_neighbors {
                break;
            }
        }
        if let Some(prev) = index.checked_sub(step).and_then(|i| rows.get(i)) {
            out.push(prev.id);
            added = true;
        }
        if !added {
            break;
        }
        step += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use {super::*, moonmail_core::MailSummary};

    fn fake_entry(id: u64, bytes: usize) -> (ReaderCacheKey, CachedMessage) {
        let font = ReaderFont::default();
        let key = ReaderCacheKey::new(MessageId(id), Renderer::Webkit, &font, Vec::new());
        let entry = CachedMessage {
            detail: MailDetail {
                summary: MailSummary {
                    id: MessageId(id),
                    sender: "a@example.org".into(),
                    address: "a@example.org".into(),
                    recipients: String::new(),
                    subject: format!("Subject {id}"),
                    snippet: String::new(),
                    date: id as i64,
                    date_label: String::new(),
                    unread: false,
                    starred: false,
                    attachments: false,
                    thread_count: 1,
                },
                text: String::new(),
                html: None,
                blob: "blob".into(),
                rfc_message_id: None,
                header_date: None,
                received_at: None,
            },
            links: ReaderLinks::default(),
            original: None,
            inspection: Ok(ReaderMessage::default()),
            document: CachedDocument::Webkit {
                style: Arc::from(""),
                plain: Arc::from("<pre>ok</pre>"),
                rich: None,
            },
            bytes,
        };
        (key, entry)
    }

    #[test]
    fn cache_enforces_entry_and_byte_limits_and_epoch_invalidation() {
        let cache = ReaderCache::with_limits(3, 10_000);
        let epoch = cache.epoch();
        for id in 1..=4 {
            let (k, v) = fake_entry(id, 2_000);
            assert!(cache.insert_if_epoch(epoch, k, v));
        }
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.total_bytes(), 6_000);
        let (k1, _) = fake_entry(1, 2_000);
        assert!(cache.get(&k1).is_none());

        // Single oversized entry (> max_bytes/2) is rejected without evicting warm neighbors.
        let (big_k, big_v) = fake_entry(99, 6_000);
        assert!(!cache.insert_if_epoch(epoch, big_k, big_v));
        assert_eq!(cache.len(), 3);

        // Per-message invalidation removes only that message.
        cache.invalidate_message(MessageId(2));
        assert_eq!(cache.len(), 2);

        // Global invalidation bumps epoch and rejects stale in-flight inserts.
        cache.invalidate_all();
        assert_eq!(cache.len(), 0);
        let (stale_k, stale_v) = fake_entry(5, 2_000);
        assert!(!cache.insert_if_epoch(epoch, stale_k, stale_v));
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn neighbor_ids_prioritize_closest_rows_in_both_directions() {
        let rows: Vec<MailSummary> = (1..=10)
            .map(|id| MailSummary {
                id: MessageId(id),
                sender: String::new(),
                address: String::new(),
                recipients: String::new(),
                subject: String::new(),
                snippet: String::new(),
                date: id as i64,
                date_label: String::new(),
                unread: false,
                starred: false,
                attachments: false,
                thread_count: 1,
            })
            .collect();
        let ids = neighbor_ids(&rows, 4, 8);
        assert_eq!(
            ids,
            [6, 4, 7, 3, 8, 2, 9, 1]
                .into_iter()
                .map(MessageId)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn native_document_estimate_counts_owned_text_and_images_against_budget() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let font = ReaderFont::default();
        let big_text = "x".repeat(64 * 1024);
        let img_bytes = vec![0x89u8; 32 * 1024];
        let b64 = STANDARD.encode(&img_bytes);
        let html = format!("<div><p>{big_text}</p><img src=\"data:image/png;base64,{b64}\"></div>");
        let doc = Arc::new(crate::native_reader::NativeDocument::parse(&html, &font));
        assert!(
            doc.estimated_bytes() >= 96 * 1024,
            "NativeDocument::estimated_bytes must count text + decoded image bytes, got {}",
            doc.estimated_bytes()
        );
        let pages = NativePages {
            revision: 1,
            plain: Some(Arc::clone(&doc)),
            rich: Some(Arc::new(crate::native_reader::NativeDocument::parse(
                &html, &font,
            ))),
        };
        assert!(
            pages.estimated_bytes() >= 192 * 1024,
            "NativePages::estimated_bytes must count both distinct plain and rich docs, got {}",
            pages.estimated_bytes()
        );

        let (_, mut base) = fake_entry(1, 0);
        base.document = CachedDocument::Native(pages);
        let estimated = CachedMessage::estimate_bytes(
            &base.detail,
            base.original.as_ref(),
            &base.inspection,
            &base.document,
        );
        assert!(
            estimated >= 192 * 1024,
            "CachedMessage::estimate_bytes must use native document size, got {estimated}"
        );
        base.bytes = estimated;

        // A cache with a 256 KiB budget has a 128 KiB single-entry cap and must
        // reject this ~192 KiB native document instead of charging a flat 16 KiB.
        let cache = ReaderCache::with_limits(8, 256 * 1024);
        let key = ReaderCacheKey::new(MessageId(1), Renderer::Native, &font, Vec::new());
        assert!(
            !cache.insert_if_epoch(cache.epoch(), key, base),
            "oversized native entry must be rejected by single-entry byte cap"
        );
    }
}
