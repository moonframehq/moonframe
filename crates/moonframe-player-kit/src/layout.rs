//! Where each part is, from the app's `Contents/Resources`.

/// The toolbox's styles and components.
pub const TOOLBOX: &str = "app";
/// The player's own shell, style and components: the packaged profile.
pub const PROFILE: &str = "bundle/app";
pub const MANIFEST: &str = "bundle/app/moonframe.toml";
pub const ICON: &str = "bundle/app/icon.png";
pub const CONTENT: &str = "content";
/// The creator's window: `main.luau`, `style.luau` and `components/`.
pub const WINDOW: &str = "content/window";
pub const WINDOW_MAIN: &str = "content/window/main.luau";
/// Read once, by the first launch.
pub const SEED: &str = "content/initial.json";
/// What the app was made from ([`crate::Info`]).
pub const INFO: &str = "content/export.json";
/// Never here: registering the window would load it as a seed each launch.
pub const FORBIDDEN_STATE: &str = "content/state.json";

/// The entry the window runs as, and the copy of it the shell mounts. Saved
/// parts are keyed by these: changing either loses every recipient's data.
pub const ENTRY_ID: &str = "app";
pub const MODULE: &str = "received:app";
pub const MOUNT_ID: &str = "shown";
