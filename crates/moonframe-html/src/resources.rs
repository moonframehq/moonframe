//! What a document may load, and the only place it loads it from.
//!
//! The engine never opens a socket, reads a file or runs a script. An image
//! source resolves only from an inline `data:image/...;base64,` URI or from
//! the [`Resources`] the caller handed over; anything else (`http:`, `file:`,
//! an unknown `cid:`) draws its `alt` text instead. A caller that wants remote
//! images fetches them itself and adds the bytes under their URL.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Which in-memory sources a document may decode images from.
///
/// The default allows both. Turning one off only narrows what loads: no
/// setting makes the engine fetch, read files, run scripts or import
/// external stylesheets, which it cannot do at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct LoadPolicy {
    /// Decode `data:image/...;base64,` sources written in the document.
    pub inline_images: bool,
    /// Decode sources found in the caller's [`Resources`].
    pub resource_images: bool,
}

impl LoadPolicy {
    /// Load no images at all; every `<img>` shows its `alt` text.
    pub const fn text_only() -> Self {
        Self {
            inline_images: false,
            resource_images: false,
        }
    }
}

impl Default for LoadPolicy {
    fn default() -> Self {
        Self {
            inline_images: true,
            resource_images: true,
        }
    }
}

/// The encoded bytes of one resource.
#[derive(Clone, Debug)]
pub enum Resource {
    /// A `data:image/...;base64,...` URI.
    DataUri(Arc<str>),
    /// Raw encoded image bytes (PNG, JPEG, GIF or WebP).
    Bytes(Arc<[u8]>),
}

/// Caller-supplied resources, keyed by the URL a document names them with
/// (`cid:logo`, `asset:icon.png`, `https://example.org/a.png`).
///
/// Lookups match the scheme case-insensitively, and for the part after it
/// also try the percent-decoded form with surrounding `<`/`>` and whitespace
/// removed, so `cid:%3Clogo%3E` finds `cid:logo`.
#[derive(Clone, Debug, Default)]
pub struct Resources {
    entries: HashMap<String, Resource>,
    fingerprint: u64,
}

impl Resources {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace the resource behind `url`.
    pub fn insert(&mut self, url: &str, resource: Resource) {
        let key = normalize_scheme(url.trim());
        let mut hasher = DefaultHasher::new();
        self.fingerprint.hash(&mut hasher);
        key.hash(&mut hasher);
        match &resource {
            Resource::DataUri(uri) => uri.hash(&mut hasher),
            Resource::Bytes(bytes) => bytes.hash(&mut hasher),
        }
        self.fingerprint = hasher.finish();
        self.entries.insert(key, resource);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// A hash of everything inserted, in order: two sets built the same way
    /// share it, so a cache keyed on it never mixes up two documents' images.
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    pub(crate) fn get(&self, src: &str) -> Option<&Resource> {
        let src = src.trim();
        // Inline data is never a key; skip copying a possibly large URI.
        if self.entries.is_empty()
            || src
                .get(..5)
                .is_some_and(|head| head.eq_ignore_ascii_case("data:"))
        {
            return None;
        }
        let key = normalize_scheme(src);
        if let Some(found) = self.entries.get(&key) {
            return Some(found);
        }
        let (scheme, rest) = key.split_once(':')?;
        let decoded = percent_encoding::percent_decode_str(rest)
            .decode_utf8()
            .ok()?;
        let bare = decoded.trim().trim_matches(|c| c == '<' || c == '>');
        self.entries.get(&format!("{scheme}:{bare}"))
    }
}

/// Lowercase the scheme of `url`, leaving the rest as written.
fn normalize_scheme(url: &str) -> String {
    match url.split_once(':') {
        Some((scheme, rest))
            if !scheme.is_empty()
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) =>
        {
            format!("{}:{rest}", scheme.to_ascii_lowercase())
        },
        _ => url.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(text: &str) -> Resource {
        Resource::DataUri(Arc::from(text))
    }

    #[test]
    fn lookups_ignore_scheme_case_percent_encoding_and_angle_brackets() {
        let mut resources = Resources::new();
        resources.insert("cid:logo@example", uri("a"));
        for src in [
            "cid:logo@example",
            "CID:logo@example",
            " cid:%3Clogo@example%3E ",
            "cid:<logo@example>",
        ] {
            assert!(resources.get(src).is_some(), "{src} should resolve");
        }
        assert!(resources.get("cid:other").is_none());
        assert!(resources.get("logo@example").is_none());
    }

    #[test]
    fn fingerprint_changes_with_content() {
        let mut a = Resources::new();
        let mut b = Resources::new();
        a.insert("cid:x", uri("one"));
        b.insert("cid:x", uri("two"));
        assert_ne!(a.fingerprint(), b.fingerprint());
        let mut c = Resources::new();
        c.insert("cid:x", uri("one"));
        assert_eq!(a.fingerprint(), c.fingerprint());
    }
}
