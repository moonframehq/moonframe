//! Moonframe: a window whose whole layout comes from Luau modules, the
//! app's own folder with the user's over it, reloaded as they change.
//!
//! The `moonframe` binary is the starter app built on this library. Another
//! app uses it the same way, as a dependency: it names itself, gives its own
//! app folder (a `main.luau`, mods, a `style.luau`), and adds what only Rust
//! can do, as native providers ([`Native`]) and views ([`HostView`]) that
//! its Luau places with `ui.view`. Moonframe brings the rest: the shell's
//! window and menus, the components, the built-in providers, themes, the
//! user's folder, packages and profiles, and the `--check`, `mod` and `app`
//! commands.
//!
//! ```no_run
//! fn main() -> std::process::ExitCode {
//!     moonframe::Moonframe::new("notes")
//!         .title("Notes")
//!         .app_id("dev.example.notes")
//!         .app_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/app"))
//!         .run()
//! }
//! ```
//!
//! Use the GPUI this crate re-exports ([`gpui_kit`]): an app links one GPUI.
//! A view hears a trackpad's rotate, smart zoom and swipe through
//! [`gestures`], beside GPUI's own `on_pinch` and `on_mouse_pressure`.

// GPUI's macros write `::gpui::` paths; this crate has GPUI through the kit.
extern crate gpui_kit as gpui;

// keep-sorted start
mod actions;
#[cfg(any(feature = "acp", feature = "chat"))]
mod agent_access;
mod agent_entries;
mod agent_files;
#[cfg(feature = "agent-map")]
mod agent_map;
mod alerts;
mod app;
mod app_icons;
mod app_menu;
mod assets;
mod awake;
mod backends;
mod branch_bar;
mod browser;
mod build;
mod capabilities;
#[cfg(feature = "capture")]
mod capture;
mod checkout;
mod cli;
mod color;
#[cfg(feature = "connections")]
mod connection_access;
mod crash;
#[cfg(feature = "studio")]
mod demos;
#[cfg(feature = "diagram")]
mod diagram;
mod dock;
mod doctor;
mod drop_corner;
#[cfg(all(test, unix, feature = "markdown"))]
mod e2e;
mod edit_menu;
mod embed;
#[cfg(feature = "profiler")]
mod frame_log;
mod front_selection;
mod gallery;
pub mod gestures;
mod helper;
mod history;
mod host_menus;
mod hosted;
mod hotkeys;
#[cfg(feature = "html")]
mod html;
mod init;
mod input;
mod inspect;
mod instance;
mod kept;
mod key_repeat;
mod keys;
mod launch;
mod launcher;
mod launchers;
mod live;
#[cfg(feature = "machine")]
mod machine;
#[cfg(not(feature = "machine"))]
#[path = "machine_left_out.rs"]
mod machine;
mod mcp;
mod mockup;
mod mod_window;
mod motion;
#[cfg(all(feature = "agent-map", target_os = "macos"))]
mod movie;
mod natives;
mod opening;
mod overlay;
mod page_pictures;
mod panel;
mod panes;
mod paste;
mod pdf;
#[cfg(any(feature = "terminal", feature = "herdr-core"))]
mod persist;
#[cfg(not(any(feature = "terminal", feature = "herdr-core")))]
#[path = "persist/sqlite.rs"]
mod persist;
mod placement;
pub mod player;
mod plugin_icon;
mod plugin_index;
mod plugin_tests;
mod plugins_page;
mod plugins_window;
#[cfg_attr(
    not(any(feature = "acp", feature = "chat")),
    path = "presence_left_out.rs"
)]
mod presence;
mod privacy;
mod profiles;
mod project;
mod question;
mod render;
#[cfg(feature = "capture")]
mod render_entry;
#[cfg(all(feature = "replay", target_os = "macos"))]
mod replay;
#[cfg(all(
    test,
    feature = "studio",
    feature = "markdown",
    any(target_os = "macos", target_os = "linux")
))]
#[path = "../examples/review/controller.rs"]
mod review_controller;
mod screen_capture;
mod settings;
#[cfg(feature = "connections")]
mod settings_window;
mod share;
mod signals;
#[cfg(feature = "env")]
mod signing_dialog;
mod status_item;
#[cfg(all(
    test,
    unix,
    feature = "studio",
    feature = "capture",
    feature = "markdown"
))]
mod studio_window;
mod terminal;
mod theme_picker;
mod themes;
mod trace;
#[cfg(feature = "tracks")]
mod tracks;
mod variants;
#[cfg(all(feature = "video", target_os = "macos"))]
mod video;
#[cfg(not(all(feature = "video", target_os = "macos")))]
#[path = "video_left_out.rs"]
mod video;
mod view_access;
mod web_page;
#[cfg(all(feature = "web-view", target_os = "macos"))]
mod web_view;
mod window_bar;
mod window_flags;
mod window_material;
mod zoom;
// keep-sorted end

#[cfg(all(
    test,
    unix,
    feature = "studio",
    feature = "capture",
    feature = "markdown"
))]
use studio_window::{edit, journey, review};

/// A backtrace for a crash report that a stripped release can still be read
/// from (`scripts/release/symbolicate.py`).
pub use crash::trace as crash_trace;
/// What an app is connected to, for Settings and its chat's card
/// ([`Moonframe::connections`]).
#[cfg(feature = "connections")]
pub use moonframe_connections as connections;
#[cfg(feature = "tokio")]
pub use moonframe_providers::AsyncHostCapability;
#[cfg(feature = "desktop")]
pub use moonframe_providers::desktop::{DesktopBinding, DesktopCapabilities};
/// The first of some places a program may be that has it, for a native
/// provider that starts one: whole paths, ones from `~/`, and names.
pub use moonframe_providers::program::{
    default_search_path as search_path, first_installed as first_program,
};
#[cfg(feature = "tokio")]
pub use moonframe_providers::{AsyncNative, on_runtime, runtime, tokio};
/// What an app needs to answer dictation itself ([`Moonframe::speech_engine`]).
#[cfg(feature = "speech")]
pub use moonframe_speech::{Cancel as SpeechCancel, SpeechEngine};
#[cfg(feature = "capture")]
pub use render_entry::{ElementBounds, RenderedEntry, render_entry};
pub use {
    app::{MainWindowOptions, open_main_window, open_main_window_with},
    browser::{WebDocumentPages, WebDocumentSlot, WebDocumentView},
    gpui_kit,
    host_menus::refresh_menus,
    hosted::{HostView, Messenger, ViewInit},
    launch::{AppOptions, EmbeddedEntries, LogLayer, Moonframe, OptionTakes, app_options},
    moonframe_core::{
        self, Data, HostPermission, HostPermissions, ListSource, Needs, SCHEMA_VERSION, Schema,
        SharedList, ViewDiagnostic, ViewLevel,
        entries::{
            BuildPolicy, CheckOptions, Diagnostic, Entries, Entry, EntryFiles, EntryKind,
            EntryState, EntryStatus, RootPolicy, Severity, ViewSnapshot,
        },
        schema,
    },
    moonframe_providers::{
        Caller, Capabilities, Handle, HostCallLimits, HostCapability, Native, Portable,
        check_entry, to_json,
        window_agent::{AgentClient, EditPermission, WindowAgent},
    },
    plugins_page::PluginsPage,
    rust_embed,
};

// Packages, the app's folders, updates and bundles: GPUI-free, in
// crates/moonframe-packages, used here under their old module names.
pub(crate) use moonframe_packages::{IDENTITY, Identity, identity};
use {
    moonframe_packages::{bundle, packages, paths, update},
    std::sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// This run's app id, set once at launch: a profile's adds its name.
pub(crate) static RUNNING_ID: OnceLock<String> = OnceLock::new();

/// Where this run's panics leave their reports, set once at launch.
pub(crate) static CRASH_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

/// Where panics leave their reports.
pub(crate) fn crash_dir() -> std::path::PathBuf {
    CRASH_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| paths::state(None).with_extension("crashes"))
}

/// The app id every window of this run opens with.
pub(crate) fn app_id() -> String {
    RUNNING_ID
        .get()
        .cloned()
        .unwrap_or_else(|| identity().id.clone())
}

/// Whether this run is a release (`--release`, or an app bundle): set once
/// at launch, read by the menus and key bindings.
pub(crate) static RELEASE: AtomicBool = AtomicBool::new(false);

/// Whether developer tools are left out; see [`RELEASE`].
pub(crate) fn release() -> bool {
    !cfg!(feature = "studio") || RELEASE.load(Ordering::Relaxed)
}

/// Where this app (or profile) keeps the user's Developer Mode choice:
/// set once at launch.
pub(crate) static DEVELOPER_FILE: OnceLock<std::path::PathBuf> = OnceLock::new();

/// The user's Developer Mode choice for this app, if they made one.
pub(crate) fn developer_choice(file: &std::path::Path) -> Option<bool> {
    match std::fs::read_to_string(file).ok()?.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Turns Developer Mode on or off for this run, and keeps the choice for
/// the next ones: the Developer menu (Components…, Inspect Element, …)
/// and their keys.
pub(crate) fn set_developer(on: bool) {
    if !cfg!(feature = "studio") {
        return;
    }
    RELEASE.store(!on, Ordering::Relaxed);
    if let Some(file) = DEVELOPER_FILE.get() {
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                std::fs::write(
                    file,
                    if on {
                        "on\n"
                    } else {
                        "off\n"
                    },
                )
            });
        if let Err(error) = written {
            tracing::warn!("cannot keep Developer Mode in {}: {error}", file.display());
        }
    }
}

/// This run's name for the menu bar: the app's title in a profile.
pub(crate) static TITLE: OnceLock<String> = OnceLock::new();

/// The app's name in the menu bar; see [`TITLE`].
pub(crate) fn title() -> String {
    TITLE
        .get()
        .cloned()
        .unwrap_or_else(|| identity().title.clone())
}

/// Whether this run opens its windows behind others (`--background`): set
/// once at launch, read by every window the app opens.
pub(crate) static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// Whether windows open without taking focus; see [`BACKGROUND`].
pub(crate) fn background() -> bool {
    BACKGROUND.load(Ordering::Relaxed)
}

/// Whether the components window shows only the chosen component's preview,
/// filling the window (`--preview-only`, for screenshots): set once at launch.
pub(crate) static PREVIEW_ONLY: AtomicBool = AtomicBool::new(false);

/// Whether the components window draws the preview alone; see [`PREVIEW_ONLY`].
pub(crate) fn preview_only() -> bool {
    PREVIEW_ONLY.load(Ordering::Relaxed)
}
