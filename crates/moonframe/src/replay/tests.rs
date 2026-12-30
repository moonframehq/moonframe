//! A window recorded, then drawn again from the recording alone.

use {
    super::{
        player::{Day, Player},
        record,
    },
    gpui_kit::WindowId,
    moonframe_core::{Node, SHELL, WindowState, Workspace},
    moonframe_packages::paths::Folders,
    moonframe_replay::Take,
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

fn drawn_again(builtin: &Path, folder: &Path) -> Node {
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
    player.with_workspace(view)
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
