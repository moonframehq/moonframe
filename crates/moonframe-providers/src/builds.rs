//! Apps whose agents write windows for the user, such as Simple.

use moonframe_core::Roots;

/// Whether the app's `chat` provider lets an agent write its own window
/// (`[settings] builds = true`).
pub fn agents_build(roots: &Roots) -> bool {
    crate::discover(roots)
        .remove("chat")
        .and_then(|(_, manifest)| manifest.ok())
        .is_some_and(|manifest| manifest.settings["builds"] == true)
}
