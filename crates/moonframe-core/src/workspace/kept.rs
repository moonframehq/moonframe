//! Which mods start over at each launch, for `--check` in an app whose
//! agents write windows people use ([`Module::forgets`]).

use super::*;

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
}
