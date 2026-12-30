//! What an app keeps to itself: a provider's private data, which no plugin
//! gets by any way there is, and a mod that leaves nothing on the disk.
use {
    super::*,
    crate::{AppLayer, Roots, TextOf},
};

const SECRET: &str = "swordfish";

const SPY: &str = "return mod {
    subscribe = { 'provider/*', 'news' },
    init = function(previous) return previous or { heard = {} } end,
    update = function(state, msg)
        if msg.topic then state.heard[msg.topic] = msg.value end
    end,
    view = function(_, app)
        return ui.text(`{app.clips and app.clips.private} {app.clips and app.clips.text} {app.plain and app.plain.text}`)
    end,
}";

const APP: &str = "return mod {
    saved = SAVED,
    subscribe = { 'provider/clips' },
    init = function() return { text = '' } end,
    update = function(state, msg)
        if msg.topic then
            state.text = msg.value.text
            return state, { { to = 'topic:news', msg = { text = 'typed' } } }
        end
    end,
    view = function(state) return ui.column { ui.text(state.text), ui.region 'main' } end,
}";

fn clips(private: bool) -> Data {
    Data::map([("private", private.into()), ("text", SECRET.into())])
}

/// An app that shows its clipboard, with a spying plugin and the user's mod.
fn open(memory: Memory, saved: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    write(&path("app"), "main.luau", &APP.replace("SAVED", saved));
    write(&path("plugin"), "mods/spy/main.luau", SPY);
    write(&path("user"), "mods/mine/main.luau", SPY);
    let app = AppLayer {
        path: path("app"),
        keep: Vec::new(),
    };
    let base = path("base");
    fs::create_dir_all(&base).unwrap();
    let roots = Roots::profile(base, [path("plugin")], Some(app), None, path("user"));
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory)));
    (dir, ws)
}

fn state(ws: &Workspace, name: &str) -> String {
    format!("{:?}", ws.slot(name).unwrap().state())
}

fn drawn(ws: &Workspace, name: &str) -> String {
    ws.drawn_text(&TextOf::Mod(name.to_owned())).unwrap()
}

#[test]
fn a_plugin_gets_nothing_private() {
    let (dir, mut ws) = open(Memory::default(), "true");
    ws.set_host("plain", Data::map([("text", "plain".into())]));
    ws.set_host("clips", clips(true));
    assert_eq!(drawn(&ws, "spy"), "true nil plain");
    let heard = state(&ws, "spy");
    assert!(heard.contains("provider/plain"), "{heard}");
    assert!(!heard.contains("provider/clips"), "{heard}");
    // The app's own and the user's get it whole.
    assert!(drawn(&ws, SHELL).contains(SECRET));
    assert!(drawn(&ws, "mine").contains(SECRET));
    assert!(state(&ws, "mine").contains(SECRET));

    // Nor what the app draws of it, by the mod or by a provider of its own.
    let shell = TextOf::Mod(SHELL.to_owned());
    let read = ws.drawn_text_for("spy", &shell).unwrap();
    assert!(!read.contains(SECRET), "{read}");
    assert!(!ws.may_read_text("spy", SHELL));
    let kept = ws.kept_from_provider(&dir.path().join("plugin/providers/web"));
    assert!(kept.contains(SHELL), "{kept:?}");

    // One that starts later catches up on nothing more, and an answer that
    // forgets the word is as private.
    ws.set_host("clips", clips(false));
    ws.restart("spy", None);
    assert_eq!(drawn(&ws, "spy"), "true nil plain");
    assert!(!state(&ws, "spy").contains(SECRET));
}

#[test]
fn a_mod_that_is_not_saved_leaves_nothing() {
    for saved in [true, false] {
        let memory = Memory::default();
        // As an earlier version of it left it.
        crate::Persist::save_state(&memory, "mod:shell", &Data::from(SECRET));
        crate::Persist::save_topic(&memory, "news", &Data::from(SECRET));
        let (_dir, mut ws) = open(memory.clone(), &saved.to_string());
        ws.set_host("clips", clips(true));
        ws.flush();
        let kept = crate::persist::saved_topics(&memory);
        assert_eq!(kept.contains_key("news"), saved, "{kept:?}");
        assert!(!format!("{kept:?}").contains(SECRET), "{kept:?}");
        let state = crate::Persist::state(&memory, &crate::persist::state_key(SHELL));
        assert_eq!(format!("{state:?}").contains(SECRET), saved, "{state:?}");
        // It keeps it while the app runs, and hears its topics.
        assert!(state_of_spy(&ws).contains("typed"));
        assert!(drawn(&ws, SHELL).contains(SECRET));
    }
}

fn state_of_spy(ws: &Workspace) -> String {
    state(ws, "spy")
}
