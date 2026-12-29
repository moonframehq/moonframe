//! Where a web page keeps its cookies and storage: with the app's other
//! pages, or apart from them under a `profile` of its mod's. A page an agent
//! works has one, so it is signed in to nothing the person did not sign in to
//! there.
//!
//! What a profile keeps stays across launches on macOS 14 and later, but for
//! the cookies a site ends with the session, which only the shared pages keep
//! (`kept_cookies`). Elsewhere, on older macOS, and in an app that keeps
//! nothing, it lasts while the page is open. [`kept`] knows which are kept,
//! for signing out of them.

#[cfg(all(feature = "browser", target_os = "macos"))]
pub(super) mod kept;

use {
    moonframe_core::Browser,
    sha2::{Digest as _, Sha256},
    std::path::Path,
};

/// A page's profile: the name its mod gave, and the store that stands for.
#[derive(Default)]
pub(crate) struct Profile {
    name: Option<String>,
    // Only the native web views read it; Linux has none yet.
    #[cfg_attr(
        not(all(feature = "browser", any(target_os = "macos", windows))),
        allow(dead_code)
    )]
    pub(super) store: Store,
    /// The folder a store that is kept is written down in.
    #[cfg(all(feature = "browser", target_os = "macos"))]
    pub(super) kept: Option<std::path::PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Store {
    /// The app's other pages' too.
    #[default]
    Shared,
    /// Kept under this identifier; as [`Self::Fleeting`] before macOS 14.
    Own([u8; 16]),
    /// Kept while the page is open.
    Fleeting,
}

impl Profile {
    /// The profile `element` of the mod `owner` names. `kept` is the folder
    /// the app keeps pages' storage in, one for each profile of the app.
    pub(super) fn new(element: &Browser, owner: &str, kept: Option<&Path>) -> Self {
        let store = match (&element.profile, kept) {
            (None, _) => Store::Shared,
            (Some(name), Some(kept)) => Store::Own(identifier(kept, owner, name)),
            (Some(_), None) => Store::Fleeting,
        };
        Self {
            name: element.profile.clone(),
            store,
            #[cfg(all(feature = "browser", target_os = "macos"))]
            kept: kept.map(Path::to_owned),
        }
    }

    /// Whether `element` asks for this one.
    pub(super) fn is(&self, element: &Browser) -> bool {
        self.name == element.profile
    }
}

/// The store of the profile `name`: another mod's of that name, or another
/// app profile's, is another store.
fn identifier(kept: &Path, owner: &str, name: &str) -> [u8; 16] {
    let mut hash = Sha256::new();
    for part in [
        kept.as_os_str().as_encoded_bytes(),
        owner.as_bytes(),
        name.as_bytes(),
    ] {
        // With its length, so two parts never read as others joined.
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let hash = hash.finalize();
    std::array::from_fn(|at| hash[at])
}

#[cfg(all(feature = "browser", any(target_os = "macos", windows)))]
impl Store {
    /// Whether it is the store the app's other pages use, with the sign-ins
    /// the person made there.
    #[cfg(target_os = "macos")]
    pub(super) fn shared(self) -> bool {
        self == Self::Shared
    }

    /// `builder`, for a page that keeps what it does here.
    pub(super) fn apply(
        self,
        builder: wry::WebViewBuilder<'static>,
    ) -> wry::WebViewBuilder<'static> {
        match self {
            Self::Shared => builder,
            // wry falls back to the shared store before macOS 14.
            #[cfg(target_os = "macos")]
            Self::Own(identifier) if objc2::available!(macos = 14.0) => {
                use wry::WebViewBuilderExtDarwin as _;
                builder.with_data_store_identifier(identifier)
            },
            Self::Own(_) | Self::Fleeting => builder.with_incognito(true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_is_one_mods_one_name_in_one_app_profile() {
        let of = |kept: &str, owner: &str, name: &str| identifier(Path::new(kept), owner, name);
        let one = of("/state/storage", "browser", "agent");
        assert_eq!(one, of("/state/storage", "browser", "agent"));
        for other in [
            of("/state/storage-work", "browser", "agent"),
            of("/state/storage", "docs", "agent"),
            of("/state/storage", "browser", "mine"),
            of("/state/storage", "browseragent", ""),
        ] {
            assert_ne!(one, other);
        }
    }
}
