//! A window recorded, then drawn again from the recording alone.

use {
    super::{
        player::{Day, Player},
        record,
    },
    gpui_kit::WindowId,
    moonframe_core::{Node, SHELL, WindowState, Workspace},
    moonframe_packages::paths::Folders,
    moonframe_replay::{Event, Look, Reader, Take, Writer},
    serde_json::json,
    std::{fs, path::Path},
};

const SHELL_SOURCE: &str = r#"
    return mod {
        init = function() return { n = 0 } end,
        update = function(state, msg) state.n += msg end,
        view = function(state, app)
            local chat = app.chat and app.chat.chats[1]
            return ui.column {
                ui.text(tostring(state.n) .. " " .. (app.label or "none")),
                ui.text(chat and chat.view.rows[1].text or "no chat"),
            }
        end,
    }
"#;

fn view(workspace: &Workspace) -> Node {
    workspace.slot(SHELL).unwrap().view().unwrap().clone()
}

/// Records a short use of the app in `builtin` to `folder`, and gives what the
/// window drew last.
fn used(builtin: &Path, folder: &Path, take: Take) -> Node {
    let mut live = Workspace::open(builtin, false);
    live.set_window(WindowState {
        size: Some((400, 300)),
        ..WindowState::default()
    });
    record::begin_for_test(folder, take, WindowId::from(1)).unwrap();
    live.witness(record::told());
    live.set_host("label", "seen".into());
    for answer in ["The sky", "The sky is blue."] {
        let rows = json!([{ "type": "answer", "key": "1", "text": answer, "streaming": false }]);
        let chats = json!({ "chats": [{ "id": "c", "view": { "rows": rows } }] });
        live.set_host("chat", super::data(&chats));
    }
    live.send("test", SHELL, 2.into());
    record::finish().unwrap().wait().unwrap();
    view(&live)
}

/// A player of the recording in `folder`, at its end.
fn played(builtin: &Path, folder: &Path) -> Player {
    let user = tempfile::tempdir().unwrap();
    let folders = Folders {
        builtin: builtin.to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    let day = Day::read(folder).unwrap();
    let end = day.end;
    let mut player = Player::open(&folders, day).unwrap();
    player.go_to(end).unwrap();
    player
}

fn drawn_again(builtin: &Path, folder: &Path) -> Node {
    let mut player = played(builtin, folder);
    player.with_app(|app| view(&app.workspace))
}

fn app() -> tempfile::TempDir {
    let builtin = tempfile::tempdir().unwrap();
    fs::write(builtin.path().join("main.luau"), SHELL_SOURCE).unwrap();
    builtin
}

#[test]
fn a_clip_draws_the_window_again_with_what_was_said() {
    let (app, kept) = (app(), tempfile::tempdir().unwrap());
    let folder = kept.path().join("clip");
    let was = used(app.path(), &folder, Take::Clip);
    assert!(format!("{was:?}").contains("The sky is blue."));
    assert_eq!(drawn_again(app.path(), &folder), was);
}

#[test]
fn a_day_draws_the_window_again_without_what_was_said() {
    let (app, kept) = (app(), tempfile::tempdir().unwrap());
    let folder = kept.path().join("day");
    let was = used(app.path(), &folder, Take::Day);
    let again = format!("{:?}", drawn_again(app.path(), &folder));
    assert!(again.contains("2 seen"), "{again}");
    // Its chat is in no history.
    assert!(!again.contains("sky"), "{again}");
    assert!(format!("{was:?}").contains("sky"));
}

/// Writes a log of a window in which `events` happened, a second apart.
fn written(folder: &Path, events: impl IntoIterator<Item = Event>) {
    let start = Event::Start {
        app: "test".to_owned(),
        unix_ms: 0,
        take: Take::Day,
    };
    let look = Event::Look(Look {
        width: 400,
        height: 300,
        dark: false,
        system_dark: None,
        active: true,
        fullscreen: false,
        zoom: 1.,
    });
    let mut log = Writer::create(&folder.join(super::LOG)).unwrap();
    let events = [start, look].into_iter().chain(events).chain([Event::End]);
    for (event, at) in events.zip((0..).step_by(1000)) {
        log.write(at, &event).unwrap();
    }
    log.finish().unwrap();
}

#[cfg(all(feature = "markdown", feature = "alacritty"))]
#[test]
fn a_terminal_in_a_recording_starts_no_shell() {
    let (app, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let shell = r#"return mod { view = function() return ui.terminal { id = "t" } end }"#;
    fs::write(app.path().join("main.luau"), shell).unwrap();
    written(folder.path(), []);
    let mut player = played(app.path(), folder.path());
    let drawn = player.with_app(|app| view(&app.workspace));
    assert!(matches!(drawn, Node::Terminal(_)), "{drawn:?}");
    let key = format!("{SHELL}/t");
    assert!(!player.with_app(|app| app.has_terminal(&key)));
}

#[test]
fn words_for_a_field_never_drawn_do_not_draw_again_and_again() {
    let (app, folder) = (app(), tempfile::tempdir().unwrap());
    let words = Event::Field("elsewhere/field".to_owned(), "words".to_owned());
    written(folder.path(), [words]);
    let mut player = played(app.path(), folder.path());
    let (end, drawn) = (player.day().end, player.took.drawn);
    for after in 1..=5 {
        assert!(!player.go_to(end + after).unwrap());
    }
    assert_eq!(player.took.drawn, drawn);
}

/// The texts of fields a recording of the window `during` types in holds.
pub(crate) fn typed_in(window: WindowId, during: impl FnOnce()) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("typed");
    record::begin_for_test(&folder, Take::Clip, window).unwrap();
    during();
    record::finish().unwrap().wait().unwrap();
    let mut log = Reader::open(&folder.join(super::LOG)).unwrap();
    let mut typed = Vec::new();
    while let Some((_, event, _)) = log.next_event().unwrap() {
        if let Event::Field(_, text) = event {
            typed.push(text);
        }
    }
    typed
}
