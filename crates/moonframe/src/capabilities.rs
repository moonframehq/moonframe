//! Compile-time capabilities, shared before the first Luau view runs.

use moonframe_core::{Persist, ReadAhead, Roots, Workspace};

/// Keep the names identical to Cargo's features. These describe what was
/// compiled in, not whether a provider is configured or a backend installed.
pub(crate) fn compiled() -> std::collections::BTreeMap<String, bool> {
    macro_rules! features {
        ($($name:literal),* $(,)?) => {
            std::collections::BTreeMap::from([$(($name.to_owned(), cfg!(feature = $name))),*])
        };
    }
    let mut compiled = features![
        // keep-sorted start
        "accounts",
        "acp",
        "agent-map",
        "agent-skill",
        "alacritty",
        "audio",
        "awake",
        "boards",
        "browser",
        "calendars",
        "capture",
        "chat",
        "chat-recording",
        "chat-ui",
        "chat-ui-activity",
        "chat-ui-composer",
        "chat-ui-embeds",
        "chat-ui-messages",
        "chat-ui-nav",
        "chat-ui-people",
        "chat-ui-primitives",
        "chat-ui-voice",
        "collections",
        "connections",
        "crash",
        "desktop",
        "diagram",
        "diskmap",
        "displays",
        "dock",
        "docs",
        "documents",
        "env",
        "exec",
        "feeds",
        "files",
        "forge",
        "fs",
        "ghostty",
        "git",
        "guard",
        "herdr-core",
        "hotkey",
        "html",
        "http",
        "launcher",
        "launchers",
        "location",
        "machine",
        "map",
        "map-benchmark",
        "map-vector",
        "markdown",
        "math",
        "mcp-servers",
        "media",
        "memories",
        "messaging",
        "metrics",
        "moondata",
        "msgvault",
        "notes",
        "parakeet",
        "past",
        "photo",
        "pi",
        "planner",
        "procs",
        "profiler",
        "projects",
        "prose",
        "replay",
        "restart",
        "runs",
        "sealed",
        "secrets",
        "share",
        "shared",
        "shell",
        "socket",
        "speech",
        "status-item",
        "storage",
        "studio",
        "syntax",
        "system",
        "tailscale",
        "tcp",
        "terminal",
        "terminals",
        "tinyasr",
        "tokio",
        "torrent",
        "torrent-native",
        "tracks",
        "transcripts",
        "updates",
        "usage",
        "video",
        "voice",
        "wasm",
        "web-view",
        "words",
        // keep-sorted end
    ];
    // Its web view is macOS's so far.
    if !cfg!(target_os = "macos") {
        compiled.insert("web-view".to_owned(), false);
    }
    compiled
}

pub(crate) fn open(
    roots: impl Into<Roots>,
    dark: bool,
    persist: Option<Box<dyn Persist>>,
) -> Workspace {
    let workspace = Workspace::open_with_capabilities(roots, dark, persist, compiled());
    crate::assets::load_app_folders(workspace.roots());
    workspace
}

/// The same for a window, whose component demos load only when its
/// Components window opens.
pub(crate) fn open_for_window(
    roots: impl Into<Roots>,
    dark: bool,
    persist: Option<Box<dyn Persist>>,
) -> Workspace {
    let workspace = Workspace::open_for_window(roots, dark, persist, compiled());
    crate::assets::load_app_folders(workspace.roots());
    workspace
}

/// [`open_for_window`], from files already read.
pub(crate) fn open_for_window_read(
    ahead: ReadAhead,
    dark: bool,
    persist: Option<Box<dyn Persist>>,
) -> Workspace {
    let workspace = Workspace::open_for_window_read(ahead, dark, persist, compiled());
    crate::assets::load_app_folders(workspace.roots());
    workspace
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    #[test]
    fn every_cargo_capability_is_exposed() {
        let manifest: toml::Value =
            toml::from_str(include_str!("../Cargo.toml")).expect("Cargo manifest");
        let features = manifest["features"].as_table().expect("features");
        let expected: std::collections::BTreeSet<_> = features
            .keys()
            .filter(|name| name.as_str() != "default")
            .cloned()
            .collect();
        assert_eq!(
            super::compiled()
                .into_keys()
                .collect::<std::collections::BTreeSet<_>>(),
            expected
        );
        #[cfg(feature = "chat-ui")]
        assert!(super::compiled()["chat-ui-voice"]);
    }

    #[test]
    fn capabilities_are_available_on_first_render_and_after_reload() {
        let dir = tempfile::tempdir().expect("temporary app");
        std::fs::write(
            dir.path().join("main.luau"),
            format!(
                r#"return mod {{ view = function(_, app)
                assert(app.capabilities.browser == {})
                assert(app.capabilities.terminal == {})
                assert(app.capabilities.alacritty == {})
                assert(app.capabilities["chat-ui"] == {})
                assert(app.capabilities["chat-ui-activity"] == {})
                assert(app.capabilities["chat-ui-composer"] == {})
                assert(app.capabilities["chat-ui-embeds"] == {})
                assert(app.capabilities["chat-ui-nav"] == {})
                return ui.text "capabilities available"
            end }}"#,
                cfg!(feature = "browser"),
                cfg!(feature = "terminal"),
                cfg!(feature = "alacritty"),
                cfg!(feature = "chat-ui"),
                cfg!(feature = "chat-ui-activity"),
                cfg!(feature = "chat-ui-composer"),
                cfg!(feature = "chat-ui-embeds"),
                cfg!(feature = "chat-ui-nav"),
            ),
        )
        .expect("shell");
        let mut workspace = super::open(dir.path(), false, None);
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        workspace.reload();
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
    }
    #[test]
    fn chat_ui_capabilities_reflect_compiled_features() {
        let map = super::compiled();
        assert_eq!(map.get("chat-ui"), Some(&cfg!(feature = "chat-ui")));
        assert_eq!(
            map.get("chat-ui-messages"),
            Some(&cfg!(feature = "chat-ui-messages"))
        );
        if cfg!(feature = "chat-ui") {
            assert_eq!(map.get("chat-ui-messages"), Some(&true));
        }
    }

    #[test]
    fn chat_ui_umbrella_enables_chat_ui_people_capability() {
        let caps = super::compiled();
        assert_eq!(caps["chat-ui"], cfg!(feature = "chat-ui"));
        assert_eq!(caps["chat-ui-people"], cfg!(feature = "chat-ui-people"));
        if cfg!(feature = "chat-ui") {
            assert!(caps["chat-ui-people"]);
        }
    }

    #[test]
    fn chat_ui_capabilities_match_compiled_features() {
        let caps = super::compiled();
        assert_eq!(caps.get("chat-ui"), Some(&cfg!(feature = "chat-ui")));
        assert_eq!(
            caps.get("chat-ui-primitives"),
            Some(&cfg!(feature = "chat-ui-primitives"))
        );
        if caps.get("chat-ui") == Some(&true) {
            assert_eq!(caps.get("chat-ui-primitives"), Some(&true));
        }
    }
}
