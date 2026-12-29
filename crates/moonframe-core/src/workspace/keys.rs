//! The modules that hear a key, or a paste, which nothing nearer takes.

use super::*;

impl Workspace {
    /// The shell, each mod and each mounted copy of a mod (a tab's
    /// `editor#1`) with `keys` of its own: who a keystroke nothing nearer
    /// takes goes to. Every copy hears it, so the one on screen does.
    pub fn mod_keys(&self) -> impl Iterator<Item = (&str, &crate::Keys)> {
        self.named_slots()
            .filter_map(|(name, slot)| Some((name, slot.keys()?)))
            .filter(|(_, keys)| !keys.is_empty())
    }

    /// The shell, each mod and each copy of one, by name.
    fn named_slots(&self) -> impl Iterator<Item = (&str, &Slot)> {
        std::iter::once((SHELL, &self.shell))
            .chain(self.mods.iter().map(|(name, slot)| (name.as_str(), slot)))
            .chain(
                self.instances
                    .iter()
                    .map(|(key, mounted)| (key.as_str(), &mounted.slot)),
            )
    }

    /// Each module with `paste` of its own, and what it hears a paste as:
    /// files or a picture pasted while no field or terminal has focus.
    pub fn mod_pastes(&self) -> impl Iterator<Item = (&str, &Data)> {
        self.named_slots()
            .filter_map(|(name, slot)| Some((name, slot.paste()?)))
    }
}
