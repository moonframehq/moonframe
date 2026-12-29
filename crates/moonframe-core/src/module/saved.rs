//! What of a mod outlives the app: its state and the topics it publishes,
//! unless it says `saved = false`. For one that holds what must not reach the
//! disk, or starts anew each time.

use super::*;

impl Module {
    /// Skip conversion for modules untouched since the previous save. A
    /// failed read stays pending; inspecting state never consumes this flag.
    ///
    /// One that is not saved leaves nothing, in place of what a version of it
    /// that was saved may have left.
    pub(crate) fn state_for_save(&mut self) -> Option<Result<Data, Error>> {
        if !self.needs_save {
            return None;
        }
        if !self.is_saved() {
            self.needs_save = false;
            return Some(Ok(Data::Nil));
        }
        let state = self.state();
        self.needs_save = state.is_err();
        Some(state)
    }

    pub(crate) fn is_saved(&self) -> bool {
        self.definition.saved
    }
}
