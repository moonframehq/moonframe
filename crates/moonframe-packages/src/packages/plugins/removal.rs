//! A removal can retire only the mods in the package actually removed.
//! Recheck their sources after removal, when a shipped copy can reappear.

use {
    super::{Contents, List, package_name},
    crate::paths::Folders,
    moonframe_core::mod_name,
    std::path::Path,
};

pub struct Removal {
    id: String,
    mods: Vec<String>,
}

impl Removal {
    /// Read only the package being removed, while its files still exist.
    pub fn new(own: &Path, query: &str) -> Result<Self, String> {
        let list = List::read(own)?;
        let id = list.find(query)?;
        let entry = &list.package[&id];
        let folder = entry.folder(own, &id);
        let name = package_name(&id);
        let contents = if entry.bundled {
            Contents::read_bundled(&folder, name)?
        } else {
            Contents::read(&folder, name)?
        };
        let mods = if contents.app.is_some() {
            Vec::new()
        } else {
            contents.mods
        };
        Ok(Self { id, mods })
    }

    /// Only after a successful uninstall. Never infer a removal from a
    /// failed read. The active layers include the app, local overrides and
    /// shipped fallbacks. A disabled installed package also keeps its data.
    pub fn gone(self, own: &Path, folders: &Folders) -> Result<Vec<String>, String> {
        // The remover always writes a list, even for the last package.
        // A missing list normally means a fresh install, but not here.
        std::fs::metadata(own.join(super::super::FILE)).map_err(|e| e.to_string())?;
        let list = List::read(own)?;
        if list.package.contains_key(&self.id) || self.mods.is_empty() {
            return Ok(Vec::new());
        }
        let roots = folders.roots();
        let mut gone = Vec::new();
        'candidate: for name in self.mods {
            if !roots.mod_candidates(&name).is_empty() {
                continue;
            }
            for (id, entry) in &list.package {
                let folder = entry.folder(own, id);
                let single = mod_name(package_name(id)) == name
                    && folder
                        .join("main.luau")
                        .try_exists()
                        .map_err(|e| e.to_string())?
                    && super::App::read(&folder)?.is_none();
                if single
                    || folder
                        .join("mods")
                        .join(&name)
                        .join("main.luau")
                        .try_exists()
                        .map_err(|e| e.to_string())?
                {
                    continue 'candidate;
                }
            }
            gone.push(name);
        }
        Ok(gone)
    }
}
