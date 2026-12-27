//! Finding the providers in the app's layers, which can be done ahead on
//! another thread: it reads every manifest and looks at every file.

use {
    crate::{
        Capabilities, Events, Kept, Manifest, Natives, ProviderOptions, Providers, Wanted,
        file_access, fingerprint::Fingerprint, options,
    },
    moonframe_core::{Error, Roots},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
    },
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
    /// How often the providers had been looked over when it was asked for.
    synced: u64,
}

impl Discovery {
    /// Finds the providers of `roots` for [`Providers::start_found`], off the
    /// main thread, with the capabilities of the options it is given.
    pub fn of(roots: Roots, capabilities: &Capabilities) -> Self {
        let found = discover_with(&roots, capabilities);
        let fingerprints = found
            .iter()
            .map(|(name, (dir, _))| (name.clone(), Fingerprint::of(dir)))
            .collect();
        Self {
            roots,
            found,
            fingerprints,
            synced: 0,
        }
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }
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
    /// [`Providers::start_configured`], with the providers already found.
    pub fn start_found(
        found: Discovery,
        build_dir: impl Into<PathBuf>,
        events: Events,
        natives: Natives,
        wanted: Option<BTreeSet<String>>,
        options: ProviderOptions,
    ) -> Self {
        let roots = found.roots().clone();
        let mut providers = Self::idle(roots, build_dir, events, natives, wanted, options);
        providers.set_discovery(found);
        providers
    }

    /// None looked for yet.
    pub(crate) fn idle(
        roots: Roots,
        build_dir: impl Into<PathBuf>,
        events: Events,
        natives: Natives,
        wanted: Option<BTreeSet<String>>,
        options: ProviderOptions,
    ) -> Self {
        let build_dir = build_dir.into();
        Self {
            last_dispatch: 0,
            roots,
            build_dir: std::path::absolute(&build_dir).unwrap_or(build_dir),
            events,
            running: BTreeMap::new(),
            natives,
            found: BTreeMap::new(),
            synced: 0,
            wanted: wanted.map_or(Wanted::All, Wanted::Names),
            kept: Kept::default(),
            options,
            write_roots: file_access::WriteRoots::default(),
        }
    }

    /// Finds the providers of the roots given. Run what this returns off
    /// the main thread.
    pub fn finder(&self) -> impl FnOnce(Roots) -> Discovery + Send + 'static {
        let (capabilities, synced) = (self.options.capabilities.clone(), self.synced);
        move |roots| Discovery {
            synced,
            ..Discovery::of(roots, &capabilities)
        }
    }

    /// Whether no provider was started, stopped or looked for since
    /// `discovery` was asked for: else it may be older than what runs.
    pub fn is_current(&self, discovery: &Discovery) -> bool {
        self.synced == discovery.synced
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
        let (find, roots) = (providers.finder(), both.clone());
        let found = std::thread::spawn(move || find(roots)).join().unwrap();
        assert!(providers.is_current(&found));
        providers.set_discovery(found);
        assert!(providers.running("sample"));
        let first = providers.running["sample"].fingerprint;
        // The same as the disk says now, so a reload leaves it running.
        let old = providers.finder()(both.clone());
        providers.set_roots(both);
        assert!(!providers.is_current(&old));
        assert_eq!(providers.running["sample"].fingerprint, first);
        providers.set_discovery(providers.finder()(app.path().into()));
        assert!(!providers.running("sample"));
    }
}
