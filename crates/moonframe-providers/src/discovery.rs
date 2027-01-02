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
        fs, io,
        path::{Path, PathBuf},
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
    /// What each manifest read held.
    texts: Vec<(PathBuf, String)>,
    /// The folders whose providers may start again, if not all.
    may: Option<Vec<PathBuf>>,
}

impl Discovery {
    /// Finds the providers of `roots` for [`Providers::start_found`], off the
    /// main thread, with the capabilities of the options it is given.
    pub fn of(roots: Roots, capabilities: &Capabilities) -> Self {
        let mut texts = Vec::new();
        let found = discover_read(&roots, capabilities, &mut |path| {
            let text = fs::read_to_string(path)?;
            texts.push((path.to_owned(), text.clone()));
            Ok(text)
        });
        let fingerprints = found
            .iter()
            .map(|(name, (dir, _))| (name.clone(), Fingerprint::of(dir)))
            .collect();
        Self {
            roots,
            found,
            fingerprints,
            synced: 0,
            texts,
            may: None,
        }
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    /// What each manifest it was found by held.
    pub fn texts(&self) -> impl Iterator<Item = (&Path, &[u8])> {
        (self.texts.iter()).map(|(path, text)| (path.as_path(), text.as_bytes()))
    }

    /// Starts no provider again that runs already, but for those in
    /// `folders`: the next look over them all does.
    pub fn restart_only(&mut self, folders: Vec<PathBuf>) {
        self.may = Some(folders);
    }
}

pub(crate) fn discover_with(roots: &Roots, capabilities: &Capabilities) -> Found {
    discover_read(roots, capabilities, &mut |path| fs::read_to_string(path))
}

fn discover_read(
    roots: &Roots,
    capabilities: &Capabilities,
    read: &mut dyn FnMut(&Path) -> io::Result<String>,
) -> Found {
    roots
        .folders("providers", "provider.toml")
        .into_iter()
        .map(|(name, dir)| {
            let manifest =
                Manifest::load_read(&name, &dir, capabilities, read).and_then(|manifest| {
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
            quitting: Default::default(),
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
    pub fn set_discovery(&mut self, mut discovery: Discovery) {
        if let Some(may) = &discovery.may {
            for (name, fingerprint) in &mut discovery.fingerprints {
                let dir = discovery.found.get(name).map(|(dir, _)| dir);
                let moved = self.found.get(name).map(|(dir, _)| dir) != dir;
                let free = dir.is_some_and(|dir| may.iter().any(|folder| dir.starts_with(folder)));
                let running = self.running.get(name).and_then(|one| one.fingerprint);
                if let Some(running) = running.filter(|_| !moved && !free) {
                    // As it was started, so it is left as it is.
                    *fingerprint = running;
                }
            }
        }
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
        std::{fs, path::PathBuf, sync::Arc},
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

    #[test]
    fn a_provider_nobody_named_is_not_started_again() {
        let app = tempfile::tempdir().unwrap();
        let dir = app.path().join("providers/sample");
        fs::create_dir_all(&dir).unwrap();
        let manifest = "kind = 'static'\nfile = 'sample.json'";
        fs::write(dir.join("provider.toml"), manifest).unwrap();
        fs::write(dir.join("sample.json"), "{}").unwrap();
        let mut providers = Providers::start(
            app.path().into(),
            app.path().join("build"),
            Arc::new(|_| {}),
        );
        let first = providers.running["sample"].fingerprint;
        assert!(first.is_some());
        fs::write(dir.join("sample.json"), "{ }").unwrap();
        let mut look = |only: Vec<PathBuf>| {
            let mut found = providers.finder()(app.path().into());
            let read = found.texts().next().unwrap();
            assert_eq!(read.1, manifest.as_bytes());
            found.restart_only(only);
            providers.set_discovery(found);
            providers.running["sample"].fingerprint
        };
        assert_eq!(look(vec![app.path().join("providers/other")]), first);
        assert_ne!(look(vec![dir]), first);
    }
}
