//! The files of the page: `third_party/excalidraw/dist`, built into the app
//! compressed and unpacked as they are asked for.

use {flate2::read::GzDecoder, std::io::Read as _};

/// The scheme the page is served through. Its keys are its own to undo with
/// (`browser::keys`).
pub(crate) const SCHEME: &str = "moonframe-excalidraw";
pub(super) const ORIGIN: &str = "moonframe-excalidraw://app";
/// The drawing, which the store writes ([`super::store`]).
pub(super) const SCENE: &str = "/scene.js";

macro_rules! files {
    ($($name:literal: $mime:literal,)+) => {
        &[$((
            concat!("/", $name),
            $mime,
            include_bytes!(concat!("../../third_party/excalidraw/dist/", $name, ".gz")),
        ),)+]
    };
}

const FILES: &[(&str, &str, &[u8])] = files![
    // keep-sorted start
    "boot.js": "text/javascript; charset=utf-8",
    "excalidraw.css": "text/css; charset=utf-8",
    "excalidraw.js": "text/javascript; charset=utf-8",
    "fonts.js": "text/javascript; charset=utf-8",
    "index.html": "text/html; charset=utf-8",
    // keep-sorted end
];

/// The file at `path`, with its type.
pub(super) fn file(path: &str) -> Option<(&'static str, Vec<u8>)> {
    let (_, mime, packed) = FILES.iter().find(|(name, ..)| *name == path)?;
    let mut body = Vec::new();
    GzDecoder::new(*packed).read_to_end(&mut body).ok()?;
    Some((mime, body))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        sha2::{Digest as _, Sha256},
    };

    #[test]
    fn the_bundle_is_the_one_its_sums_name() {
        let sums = include_str!("../../third_party/excalidraw/dist/SHA256SUMS");
        let named: Vec<_> = sums
            .lines()
            .filter_map(|line| line.split_once("  "))
            .collect();
        assert_eq!(named.len(), FILES.len());
        for (sum, name) in named {
            let (_, body) = file(&format!("/{name}")).unwrap();
            let found: String = Sha256::digest(&body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(found, sum, "{name}: run `just excalidraw`");
        }
    }

    #[test]
    fn every_file_the_page_names_is_served() {
        let (_, page) = file("/index.html").unwrap();
        let page = String::from_utf8(page).unwrap();
        let named: Vec<_> = page
            .split('"')
            .filter(|text| text.ends_with(".js") || text.ends_with(".css"))
            .map(|name| format!("/{name}"))
            .collect();
        assert!(!named.is_empty());
        for name in named {
            assert!(name == SCENE || file(&name).is_some(), "{name}");
        }
        assert!(file("/../Cargo.toml").is_none());
    }
}
