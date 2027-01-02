//! Which components ran in a module's Luau state.
use {super::*, std::path::Path};

impl Module {
    pub(crate) fn has_loaded_component(&self, name: &str) -> Result<bool, Error> {
        crate::component::has_loaded(&self.lua, name)
    }

    /// Whether `of` holds for the file of each component that ran in it.
    pub(crate) fn ran_only(&self, of: impl Fn(&Path) -> bool) -> bool {
        crate::component::ran_only(&self.lua, of)
    }

    pub(crate) fn loaded_components(&self) -> Result<Vec<String>, Error> {
        crate::component::loaded_names(&self.lua)
    }
}
