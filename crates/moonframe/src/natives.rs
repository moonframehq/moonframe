//! The native providers this build has: Rust linked into the app, each
//! behind its own cargo feature. A provider folder with `kind = "native"`
//! runs the one registered under its name; an app on the library adds its
//! own with `Moonframe::native`.
//!
//! A built-in one a feature leaves out is still registered, as
//! [`LeftOut`]: its `app.<name>` stays nil, as mods already allow, so an
//! app built without `git` shows no error for the starter's mods reading
//! `app.git`. Only a message to it fails, as that asks for something.

use {
    crate::{Data, Handle, Native},
    moonframe_providers::Natives,
    std::sync::Arc,
};

// keep-sorted start
mod data_sources;
mod launcher_apps;
#[cfg(all(unix, feature = "tailscale"))]
mod tailscale;
// keep-sorted end

pub(crate) fn natives(_windows: &crate::app::Windows) -> Natives {
    let built_in: &[(&str, fn() -> Box<dyn Native>)] = &[
        // keep-sorted start
        ("about", about),
        ("accounts", accounts),
        ("acp", acp),
        ("agent_skill", agent_skill),
        ("audio", audio),
        ("boards", boards),
        ("calendars", calendars),
        #[cfg(not(feature = "chat"))]
        ("chat", chat),
        ("clock", moonframe_providers::clock::native),
        ("connections", connections),
        ("data_sources", data_sources::native),
        // The demo gallery's (examples/demo): it opens apps on this binary.
        #[cfg(feature = "studio")]
        ("demos", crate::demos::native),
        ("diagrams", diagrams),
        ("diskmap", diskmap),
        ("docs", docs),
        ("edit", edit),
        ("env", env),
        ("events", events),
        ("feeds", feeds),
        ("files", files),
        ("folders", folders),
        ("fs", fs),
        ("git", git),
        ("github", github),
        ("gitlab", gitlab),
        ("history", history),
        ("jobs", jobs),
        ("launcher_apps", launcher_apps::native),
        ("library", library),
        ("location", location),
        ("mcp", mcp),
        ("media", media),
        ("memories", memories),
        ("metrics", metrics),
        ("msgvault", msgvault),
        ("notes", notes),
        ("past", past),
        ("photo", photo),
        ("pi", pi),
        ("planner", planner),
        ("procs", procs),
        ("projects", projects),
        ("repo", repo),
        ("runs", runs),
        ("shared", shared),
        ("shell", shell),
        ("speech", speech),
        #[cfg(all(unix, feature = "tailscale"))]
        ("tailscale", tailscale::native),
        #[cfg(not(all(unix, feature = "tailscale")))]
        ("tailscale", || Box::new(LeftOut)),
        ("terminals", terminals),
        ("torrent", torrent),
        ("usage", usage),
        ("voice", voice),
        ("words", words),
        // keep-sorted end
    ];
    let mut natives = Natives::default();
    natives.extend(built_in.iter().map(|&(name, make)| {
        let factory: Arc<dyn Fn() -> Box<dyn Native> + Send + Sync> = Arc::new(make);
        (name.to_owned(), factory)
    }));
    #[cfg(feature = "chat")]
    {
        let helpers = _windows.helpers.clone();
        natives.insert(
            "chat".into(),
            Arc::new(move || {
                #[cfg(feature = "env")]
                let chats = moonframe_chat::Chats::with_link_copy(crate::signing_dialog::copy_link);
                #[cfg(not(feature = "env"))]
                let chats = moonframe_chat::Chats::default();
                Box::new(
                    chats
                        .with_helpers(helpers.clone())
                        .with_window_capabilities(crate::capabilities::compiled),
                )
            }),
        );
    }
    natives
}

#[cfg(feature = "accounts")]
fn accounts() -> Box<dyn Native> {
    moonframe_accounts::native()
}

#[cfg(not(feature = "accounts"))]
fn accounts() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "acp")]
fn acp() -> Box<dyn Native> {
    moonframe_acp::native()
}

#[cfg(feature = "agent-skill")]
fn agent_skill() -> Box<dyn Native> {
    moonframe_agent_skill::native()
}

#[cfg(not(feature = "agent-skill"))]
fn agent_skill() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "audio")]
fn audio() -> Box<dyn Native> {
    moonframe_audio::native()
}

#[cfg(feature = "msgvault")]
fn msgvault() -> Box<dyn Native> {
    moonframe_msgvault::native()
}

#[cfg(not(feature = "msgvault"))]
fn msgvault() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "boards")]
fn boards() -> Box<dyn Native> {
    #[cfg(feature = "chat")]
    moonframe_chat::set_copy_fill(moonframe_boards::fill);
    moonframe_boards::native()
}

#[cfg(not(feature = "boards"))]
fn boards() -> Box<dyn Native> {
    Box::new(LeftOut)
}

fn about() -> Box<dyn Native> {
    moonframe_providers::about::native(&crate::identity().version, env!("CARGO_PKG_VERSION"))
}

#[cfg(feature = "calendars")]
fn calendars() -> Box<dyn Native> {
    moonframe_calendars::native()
}

#[cfg(not(feature = "calendars"))]
fn calendars() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "chat")]
fn jobs() -> Box<dyn Native> {
    moonframe_chat::jobs()
}

#[cfg(not(feature = "chat"))]
fn jobs() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "connections")]
#[path = "natives/connections.rs"]
mod connection_asks;

#[cfg(feature = "connections")]
fn connections() -> Box<dyn Native> {
    connection_asks::native()
}

#[cfg(not(feature = "connections"))]
fn connections() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "events")]
fn events() -> Box<dyn Native> {
    moonframe_events::native()
}

#[cfg(not(feature = "events"))]
fn events() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "feeds")]
fn feeds() -> Box<dyn Native> {
    moonframe_feeds::native()
}

#[cfg(not(feature = "feeds"))]
fn feeds() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "location")]
fn location() -> Box<dyn Native> {
    moonframe_location::native()
}

#[cfg(not(feature = "location"))]
fn location() -> Box<dyn Native> {
    Box::new(LeftOut)
}

/// The files the provider `name`, built into the app, keeps for the user in
/// a place of its own.
pub(crate) fn kept_files(name: &str) -> Vec<std::path::PathBuf> {
    #[cfg(feature = "memories")]
    if name == "memories" {
        return moonframe_packages::space::database(&moonframe_memories::file()).into();
    }
    #[cfg(feature = "photo")]
    if name == "photo" {
        return vec![photo_root(&crate::paths::state_dir())];
    }
    let _ = name;
    Vec::new()
}

#[cfg(feature = "memories")]
fn memories() -> Box<dyn Native> {
    moonframe_memories::native()
}

#[cfg(not(feature = "memories"))]
fn memories() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "shared")]
fn shared() -> Box<dyn Native> {
    moonframe_sync::provider::native()
}

#[cfg(not(feature = "shared"))]
fn shared() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "mcp-servers")]
fn mcp() -> Box<dyn Native> {
    moonframe_mcp_servers::native()
}

#[cfg(not(feature = "mcp-servers"))]
fn mcp() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "diskmap")]
fn diskmap() -> Box<dyn Native> {
    #[cfg(feature = "fs")]
    return moonframe_diskmap::native_with_reveal(folder_views::reveal);
    #[cfg(not(feature = "fs"))]
    moonframe_diskmap::native()
}

#[cfg(feature = "docs")]
fn docs() -> Box<dyn Native> {
    moonframe_docs::native()
}

#[cfg(feature = "docs")]
fn files() -> Box<dyn Native> {
    moonframe_docs::explorer::native()
}

#[cfg(all(feature = "fs", target_os = "macos"))]
mod file_clipboard;
#[cfg(all(feature = "fs", target_os = "macos"))]
mod file_services;
#[cfg(all(feature = "fs", target_os = "macos"))]
pub(crate) mod quicklook;

#[cfg(feature = "fs")]
mod file_windows;
#[cfg(feature = "fs")]
#[path = "natives/folders.rs"]
mod folder_views;

#[cfg(feature = "fs")]
fn fs() -> Box<dyn Native> {
    Box::new(file_windows::Windows::new())
}

#[cfg(feature = "fs")]
fn folders() -> Box<dyn Native> {
    Box::new(folder_views::Folders::default())
}

#[cfg(feature = "fs")]
fn file_session(moves: moonframe_fs::ClipboardMoves) -> Box<dyn Native> {
    #[cfg(target_os = "macos")]
    let board = Some(Box::new(file_clipboard::System) as Box<dyn moonframe_fs::FileClipboard>);
    #[cfg(not(target_os = "macos"))]
    let board = None;
    #[cfg(target_os = "macos")]
    let desktop = Some(file_services::SERVICES);
    #[cfg(not(target_os = "macos"))]
    let desktop = None;
    moonframe_fs::with_services(crate::paths::images(), board, desktop, moves)
}

#[cfg(feature = "git")]
fn git() -> Box<dyn Native> {
    moonframe_git::native()
}

#[cfg(feature = "forge")]
fn github() -> Box<dyn Native> {
    moonframe_forge::github()
}

#[cfg(feature = "forge")]
fn gitlab() -> Box<dyn Native> {
    moonframe_forge::gitlab()
}

#[cfg(feature = "transcripts")]
fn history() -> Box<dyn Native> {
    moonframe_transcripts::native()
}

#[cfg(feature = "documents")]
fn library() -> Box<dyn Native> {
    moonframe_documents::native()
}

#[cfg(feature = "media")]
fn media() -> Box<dyn Native> {
    moonframe_media::native()
}

#[cfg(feature = "notes")]
fn notes() -> Box<dyn Native> {
    moonframe_notes::native()
}

#[cfg(feature = "photo")]
fn photo_root(state: &std::path::Path) -> std::path::PathBuf {
    state.join("photo")
}

#[cfg(all(test, feature = "photo"))]
#[test]
#[allow(clippy::unwrap_used)]
fn photo_storage_includes_imports_and_excludes_references() {
    use moonframe_packages::space::used;
    let temp = tempfile::tempdir().unwrap();
    let root = photo_root(temp.path());
    let imports = root.join("originals");
    std::fs::create_dir_all(&imports).unwrap();
    let before = used(&root);
    std::fs::write(imports.join("a.png"), [1; 16384]).unwrap();
    std::fs::write(root.join("backup.sqlite"), [2; 8192]).unwrap();
    let after = used(&root);
    assert!(after >= before + 24576);
    std::fs::write(temp.path().join("outside.png"), [1; 16384]).unwrap();
    assert_eq!(used(&root), after);
    assert_eq!(kept_files("photo"), vec![photo_root(
        &crate::paths::state_dir()
    )]);
}

#[cfg(feature = "photo")]
fn photo() -> Box<dyn Native> {
    moonframe_photo::native(
        crate::paths::images(),
        photo_root(&crate::paths::state_dir()),
    )
}

#[cfg(not(feature = "photo"))]
fn photo() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "past")]
fn past() -> Box<dyn Native> {
    moonframe_past::native()
}

#[cfg(not(feature = "past"))]
fn past() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "runs")]
fn runs() -> Box<dyn Native> {
    moonframe_runs::native()
}

#[cfg(not(feature = "runs"))]
fn runs() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "metrics")]
fn metrics() -> Box<dyn Native> {
    let profile = moonframe_providers::profile();
    let activity = crate::paths::activity(profile);
    moonframe_metrics::native(moonframe_metrics::Places {
        store: activity.with_file_name(format!("metrics-{}.sqlite", profile.unwrap_or("default"))),
        activity,
    })
}

#[cfg(not(feature = "metrics"))]
fn metrics() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "pi")]
fn pi() -> Box<dyn Native> {
    moonframe_pi::pi()
}

#[cfg(feature = "planner")]
fn planner() -> Box<dyn Native> {
    moonframe_planner::native()
}

#[cfg(feature = "procs")]
fn procs() -> Box<dyn Native> {
    moonframe_procs::native()
}

#[cfg(feature = "projects")]
fn projects() -> Box<dyn Native> {
    moonframe_projects::native()
}

#[cfg(feature = "pi")]
fn repo() -> Box<dyn Native> {
    moonframe_pi::repo()
}

#[cfg(feature = "shell")]
fn shell() -> Box<dyn Native> {
    moonframe_shell::native()
}

#[cfg(feature = "speech")]
fn speech() -> Box<dyn Native> {
    moonframe_speech::native()
}

#[cfg(feature = "terminals")]
fn terminals() -> Box<dyn Native> {
    moonframe_terminals::native()
}

#[cfg(feature = "torrent")]
fn torrent() -> Box<dyn Native> {
    moonframe_torrent::native()
}

#[cfg(feature = "usage")]
fn usage() -> Box<dyn Native> {
    moonframe_usage::native()
}

#[cfg(feature = "voice")]
fn voice() -> Box<dyn Native> {
    moonframe_speech::talk()
}

#[cfg(not(feature = "voice"))]
fn voice() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "words")]
fn words() -> Box<dyn Native> {
    moonframe_speech::words()
}

#[cfg(not(feature = "acp"))]
fn acp() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "audio"))]
fn audio() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "chat"))]
fn chat() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "shell"))]
fn shell() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "tracks")]
fn edit() -> Box<dyn Native> {
    moonframe_edits::native()
}

#[cfg(not(feature = "tracks"))]
fn edit() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "env")]
fn env() -> Box<dyn Native> {
    moonframe_env::native_with_signing(crate::signing_dialog::show, crate::signing_dialog::copy)
}

#[cfg(not(feature = "env"))]
fn env() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(feature = "diagram")]
fn diagrams() -> Box<dyn Native> {
    moonframe_diagrams::native()
}

#[cfg(not(feature = "diagram"))]
fn diagrams() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "diskmap"))]
fn diskmap() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "docs"))]
fn docs() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "docs"))]
fn files() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "fs"))]
fn folders() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "fs"))]
fn fs() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "git"))]
fn git() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "forge"))]
fn github() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "forge"))]
fn gitlab() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "transcripts"))]
fn history() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "documents"))]
fn library() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "media"))]
fn media() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "notes"))]
fn notes() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "pi"))]
fn pi() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "planner"))]
fn planner() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "procs"))]
fn procs() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "projects"))]
fn projects() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "pi"))]
fn repo() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "speech"))]
fn speech() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "terminals"))]
fn terminals() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "torrent"))]
fn torrent() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "usage"))]
fn usage() -> Box<dyn Native> {
    Box::new(LeftOut)
}

#[cfg(not(feature = "words"))]
fn words() -> Box<dyn Native> {
    Box::new(LeftOut)
}

/// A built-in provider this build leaves out: it publishes nothing.
// With every feature on, only the tests make one.
#[cfg_attr(
    all(
        feature = "accounts",
        feature = "acp",
        feature = "agent-skill",
        feature = "audio",
        feature = "boards",
        feature = "calendars",
        feature = "chat",
        feature = "connections",
        feature = "diagram",
        feature = "diskmap",
        feature = "docs",
        feature = "documents",
        feature = "events",
        feature = "feeds",
        feature = "forge",
        feature = "git",
        feature = "location",
        feature = "media",
        feature = "memories",
        feature = "msgvault",
        feature = "notes",
        feature = "past",
        feature = "photo",
        feature = "pi",
        feature = "planner",
        feature = "procs",
        feature = "projects",
        feature = "runs",
        feature = "transcripts",
        feature = "shell",
        feature = "speech",
        feature = "terminals",
        feature = "torrent",
        feature = "tracks",
        feature = "usage",
        feature = "voice",
        feature = "words"
    ),
    allow(dead_code)
)]
struct LeftOut;

impl Native for LeftOut {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        tracing::debug!("provider {}: left out of this build", host.name());
        Ok(())
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, _message: Data) {
        host.fail(format!(
            "{from} asked `{}`, which this build leaves out; enable its feature",
            host.name()
        ));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        moonframe_providers::Event,
        std::sync::{Arc, Mutex},
    };

    #[cfg(feature = "chat")]
    #[test]
    fn desktop_advertises_shared_notes_only_with_clipboard_and_shell_access() {
        let app = crate::Moonframe::new("simple");
        for starter in ["shell", "other"] {
            let mut chat = app.natives["chat"]();
            let dir = tempfile::tempdir().unwrap();
            let settings = moonframe_providers::from_json(&serde_json::json!({
                "helpers": true, "starters": [starter], "store": dir.path().join("chats.json")
            }))
            .unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let host = Handle::new(
                "chat",
                dir.path(),
                settings,
                Arc::new(move |event| {
                    if let Event::Published { data, .. } = event {
                        let _ = tx.send(moonframe_providers::to_json(&data));
                    }
                }),
            );
            chat.start(&host).unwrap();
            // With no chats the bound bridge reaches State::parent and refuses
            // the request. An unattached bridge would report disabled helpers.
            assert_eq!(
                app.windows
                    .helpers
                    .propose("missing", String::new(), Vec::new())
                    .unwrap_err(),
                "Only a local Simple chat can ask for helpers"
            );
            let published = rx.try_iter().last().expect("initial chat state");
            assert_eq!(
                published["shared_notes"] == true,
                cfg!(feature = "env") && starter == "shell"
            );
        }
    }

    #[test]
    fn a_left_out_provider_stays_quiet_until_asked() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events: moonframe_providers::Events = {
            let seen = Arc::clone(&seen);
            Arc::new(move |event| seen.lock().unwrap().push(event))
        };
        let host = Handle::new("git", std::path::Path::new("."), Data::Nil, events);
        let mut left_out = LeftOut;
        left_out.start(&host).unwrap();
        left_out.tick(&host);
        assert!(seen.lock().unwrap().is_empty(), "it published or failed");
        left_out.receive(&host, "status", Data::from("commit"));
        assert!(matches!(&seen.lock().unwrap()[..], [Event::Failed { .. }]));
    }

    #[cfg(all(feature = "chat", feature = "env"))]
    #[test]
    fn desktop_helpers_keep_the_invitation_clipboard() {
        let app = crate::Moonframe::new("simple");
        let mut chat = app.natives["chat"]();
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("no-acp");
        std::fs::write(&stub, "").unwrap();
        let settings = moonframe_providers::from_json(&serde_json::json!({
            "helpers": true, "program": stub, "starters": ["shell"],
            "store": dir.path().join("chats.json"), "share_relay": {}
        }))
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let host = Handle::new(
            "chat",
            dir.path(),
            settings,
            Arc::new(move |event| {
                if let Event::Sent { msg, .. } = event {
                    let _ = tx.send(moonframe_providers::to_json(&msg));
                }
            }),
        );
        chat.start(&host).unwrap();
        assert_eq!(
            app.windows
                .helpers
                .propose("window-1", "window-1".into(), vec![]),
            Err("Only a local Simple chat can ask for helpers".into())
        );
        // An invalid relay stops setup after the clipboard check, before any dial.
        let start = moonframe_providers::from_json(&serde_json::json!({
            "note": "start", "name": "Anna"
        }))
        .unwrap();
        chat.receive(&host, "shell/shared-note#live", start);
        assert_eq!(
            rx.try_recv().unwrap()["failed"],
            "Check your private relay settings."
        );
    }

    #[test]
    fn every_built_in_native_is_registered() {
        let natives = natives(&crate::app::Windows::default());
        for name in [
            "about",
            "accounts",
            "acp",
            "agent_skill",
            "audio",
            "boards",
            "calendars",
            "chat",
            "clock",
            "connections",
            "data_sources",
            "diagrams",
            "diskmap",
            "docs",
            "edit",
            "events",
            "feeds",
            "files",
            "git",
            "github",
            "gitlab",
            "jobs",
            "launcher_apps",
            "library",
            "location",
            "media",
            "memories",
            "msgvault",
            "notes",
            "past",
            "photo",
            "pi",
            "procs",
            "projects",
            "repo",
            "runs",
            "shell",
            "terminals",
            "torrent",
            "usage",
            "voice",
            "words",
        ] {
            assert!(natives.contains_key(name), "{name}");
        }
    }
}
