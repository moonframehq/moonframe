//! Which mods start over at each launch, for `--check` in an app whose
//! agents write windows people use ([`Module::forgets`]), and for the check
//! of an exported one (`crate::player_check`).

use super::*;

/// How a part of a window (the mod, or what it drew) keeps its state.
pub(crate) struct Kept {
    /// The file it is from.
    pub(crate) source: Option<PathBuf>,
    /// Not with `saved = false`.
    pub(crate) saved: bool,
    /// An `update` changes what it has.
    pub(crate) changes: bool,
    /// Its `init` ignores what was kept.
    pub(crate) forgets: bool,
}

impl Workspace {
    /// The mods whose file is under `folder` that keep state but whose
    /// `init` ignores `previous`, so what the user did there is lost. Each
    /// is run again on its own: nothing here changes.
    pub fn forgetful(&self, folder: &Path) -> Vec<&str> {
        self.mods
            .iter()
            .filter(|(_, slot)| slot.source().is_some_and(|file| file.starts_with(folder)))
            .filter(|(name, slot)| self.forgets(name, slot).unwrap_or(false))
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// `None` when it can't tell: it did not load, which is told already.
    fn forgets(&self, name: &str, slot: &Slot) -> Option<bool> {
        let source = slot.module.as_ref()?.capture_source.clone()?;
        let first = slot.state()?.ok()?;
        let module =
            Module::stage(name, &source, &first, &slot.props, self.library_for(name)).ok()?;
        module.forgets(&first).ok()
    }

    /// Every instance drawn, by its key.
    pub(crate) fn instance_keys(&self) -> impl Iterator<Item = &str> {
        self.instances.keys().map(String::as_str)
    }

    /// Each drawn part of the mounted copy `copy`, by its key. It runs their
    /// `init` again where they are: only for a workspace dropped right after.
    pub(crate) fn kept_parts(&self, copy: &str) -> BTreeMap<String, Kept> {
        let within = format!("{copy}/");
        let parts = self
            .instances
            .iter()
            .filter(|(key, _)| *key == copy || key.starts_with(&within));
        parts
            .filter_map(|(key, mounted)| {
                let slot = &mounted.slot;
                let module = slot.module.as_ref()?;
                let source = slot.source().map(Path::to_owned);
                Some((key.clone(), Kept {
                    saved: module.is_saved(),
                    changes: module.changes(),
                    forgets: module.forgets_kept(source.as_deref()).unwrap_or(false),
                    source,
                }))
            })
            .collect()
    }
}
