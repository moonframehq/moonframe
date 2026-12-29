//! Which components the mods of an installed package use: the package's own.
//!
//! All the packages share one set of names, where one package's component
//! stands for the others' ([`Roots::components`]). A component runs as the mod
//! that uses it, with all that mod may do, such as changing the user's issues
//! on a click. So another package's must never stand in for one its author
//! wrote, whatever either was allowed.

use super::*;

impl Roots {
    /// By mod, its package's own components, for those mods that would get
    /// another package's, or none, by [`Roots::components`]; `chosen` is what
    /// that gave. A name the app has is not among them: that is the app's,
    /// unless the user agreed otherwise ([`Replaces`]).
    pub(crate) fn packaged_components(
        &self,
        chosen: &BTreeMap<String, PathBuf>,
    ) -> BTreeMap<String, BTreeMap<String, PathBuf>> {
        if self.layers.iter().all(|layer| layer.plugin.is_none()) {
            return BTreeMap::new();
        }
        let mut own: Vec<BTreeMap<String, PathBuf>> = Vec::new();
        let mut brought: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut the_apps = BTreeSet::new();
        for layer in &self.layers {
            if layer.single_mod() || !layer.brings("components") {
                // One mod and no component: nobody else's can take its place.
                continue;
            }
            let files = files_in(std::iter::once(layer.path.as_path()), "components", "luau");
            if layer.plugin.is_none() {
                the_apps.extend(files.into_keys());
                continue;
            }
            for name in layer.mods() {
                brought.entry(name).or_default().push(own.len());
            }
            own.push(files);
        }
        for files in &mut own {
            files.retain(|name, _| !the_apps.contains(name));
        }
        (brought.into_iter())
            .filter_map(|(name, by)| {
                // Of two packages with one mod, the lower one's runs when the
                // other's does not load: it must not get that one's.
                let [only] = by[..] else {
                    return None;
                };
                let files = &own[only];
                let taken = (files.iter()).any(|(name, path)| chosen.get(name) != Some(path));
                (taken && !self.entries.contains_key(&name)).then(|| (name, files.clone()))
            })
            .collect()
    }
}

impl Layer {
    /// The mods in its `mods` folder that count.
    fn mods(&self) -> Vec<String> {
        let folders = disk::list(&self.path.join("mods")).unwrap_or_default();
        (folders.iter())
            .filter(|path| disk::is_file(&path.join("main.luau")))
            .filter_map(|path| path.file_name()?.to_str())
            .filter(|name| self.brings_mod(name))
            .map(str::to_owned)
            .collect()
    }
}
