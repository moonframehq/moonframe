//! Finding the providers in the app's layers, which can be done ahead on
//! another thread: it reads every manifest and looks at every file.

use {
    crate::{Capabilities, Manifest, Providers, fingerprint::Fingerprint, options},
    moonframe_core::{Error, Roots},
    std::{collections::BTreeMap, path::PathBuf},
};

/// Each provider's folder and manifest, by name.
pub(crate) type Found = BTreeMap<String, (PathBuf, Result<Manifest, Error>)>;
/// What the providers' folders hold, by name.
pub(crate) type Fingerprints = BTreeMap<String, Fingerprint>;

/// The providers of some layers, as they were found.
pub struct Discovery {
    roots: Roots,
    found: Found,
    fingerprints: Fingerprints,
}

pub(crate) fn discover_with(roots: &Roots, capabilities: &Capabilities) -> Found {
    roots
        .folders("providers", "provider.toml")
        .into_iter()
        .map(|(name, dir)| {
            let manifest = Manifest::load_with(&name, &dir, capabilities).and_then(|manifest| {
                if let Some(entry) = roots.external_entries().get(&name) {
                    options::check_policy(&manifest, &dir, &entry.policy)?;
                }
                Ok(manifest)
            });
            (name, (dir, manifest))
        })
        .collect()
}

impl Providers {
    /// Finds the providers of `roots`. Run what this returns off the main
    /// thread.
    pub fn finder(&self, roots: Roots) -> impl FnOnce() -> Discovery + Send + 'static {
        let capabilities = self.options.capabilities.clone();
        move || {
            let found = discover_with(&roots, &capabilities);
            let fingerprints = found
                .iter()
                .map(|(name, (dir, _))| (name.clone(), Fingerprint::of(dir)))
                .collect();
            Discovery {
                roots,
                found,
                fingerprints,
            }
        }
    }

    /// [`Providers::set_roots`], with the providers already found.
    pub fn set_discovery(&mut self, discovery: Discovery) {
        self.roots = discovery.roots;
        self.found = discovery.found;
        self.write_roots.refresh(&self.found);
        self.sync(discovery.fingerprints);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::Providers,
        moonframe_core::Roots,
        std::{fs, sync::Arc},
    };

    #[test]
    fn found_ahead_providers_start_and_stay() {
        let app = tempfile::tempdir().unwrap();
        let more = tempfile::tempdir().unwrap();
        let dir = more.path().join("providers/sample");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("provider.toml"),
            "kind = 'static'\nfile = 'sample.json'",
        )
        .unwrap();
        fs::write(dir.join("sample.json"), "{}").unwrap();
        let mut providers = Providers::start(
            app.path().into(),
            app.path().join("build"),
            Arc::new(|_| {}),
        );
        assert!(!providers.running("sample"));
        let both = Roots::new([app.path().to_owned(), more.path().to_owned()]);
        let find = providers.finder(both.clone());
        let found = std::thread::spawn(find).join().unwrap();
        providers.set_discovery(found);
        assert!(providers.running("sample"));
        let first = providers.running["sample"].fingerprint;
        // The same as the disk says now, so a reload leaves it running.
        providers.set_roots(both);
        assert_eq!(providers.running["sample"].fingerprint, first);
        providers.set_discovery(providers.finder(app.path().into())());
        assert!(!providers.running("sample"));
    }
}
