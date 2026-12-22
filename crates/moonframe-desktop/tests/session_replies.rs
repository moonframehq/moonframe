//! Delay and reorder real shell messages independently of the provider worker.
#![allow(clippy::unwrap_used)]
use {
    moonframe_core::{AppLayer, Data, Roots, Workspace},
    moonframe_providers::from_json,
    serde_json::{Value, json},
    std::path::Path,
};

fn send(ws: &mut Workspace, message: Value) {
    ws.send("desktop_session", "shell", from_json(&message).unwrap());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn request(ws: &mut Workspace, action: &str) -> Data {
    ws.take_outbox()
        .into_iter()
        .find(|(provider, _, message)| {
            provider == "desktop_session" && message.get("action") == Some(&Data::from(action))
        })
        .unwrap()
        .2
}

fn id(message: &Data) -> String {
    message.get("request").unwrap().as_str().unwrap().to_owned()
}

fn opening() -> (Workspace, Data) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/desktop-session"),
        keep: vec![],
    });
    let mut ws = Workspace::open_with(roots, false, None);
    ws.set_host(
        "desktop_session",
        from_json(&json!({"epoch":"start"})).unwrap(),
    );
    let restore = request(&mut ws, "restore");
    send(
        &mut ws,
        json!({"desktop_session":{"action":"restore","request":id(&restore),"ok":true,
        "documents":{"note":{"state":"clean","edit":"1"}, "song":{"status":"ready"}},"views":{}}}),
    );
    let open = request(&mut ws, "open");
    (ws, open)
}

#[test]
fn a_restore_summary_cannot_enable_typing_before_the_text_arrives() {
    let (mut ws, _) = opening();
    send(&mut ws, json!({"typed":true,"value":"premature"}));
    send(&mut ws, json!({"note":"save"}));
    assert!(ws.take_outbox().is_empty());
    let state = ws.shell().state().unwrap().unwrap();
    assert_eq!(state.get("loaded"), Some(&Data::Bool(false)));
    assert_eq!(state.get("text"), Some(&Data::from("")));
}

fn demo() -> Workspace {
    let (mut ws, open) = opening();
    send(
        &mut ws,
        json!({"desktop_session":{"action":"open","document":"note","request":id(&open),
        "ok":true,"text":"seed","edit":"1","state":"clean"}}),
    );
    ws
}

#[test]
fn earlier_answers_never_roll_back_typing_or_reopen_over_a_refused_edit() {
    let mut ws = demo();
    send(&mut ws, json!({"note":"save"}));
    let save = request(&mut ws, "save");
    send(&mut ws, json!({"typed":true,"value":"first"}));
    let first = request(&mut ws, "edit");
    send(
        &mut ws,
        json!({"desktop_session":{"action":"save","document":"note","request":id(&save),
        "ok":true,"state":"clean","edit":"1","text":"seed"}}),
    );
    let state = ws.shell().state().unwrap().unwrap();
    assert_eq!(state.get("text"), Some(&Data::from("first")));
    send(&mut ws, json!({"typed":true,"value":"second"}));
    let second = request(&mut ws, "edit");
    assert_eq!(second.get("edit"), Some(&Data::from("2")));
    send(
        &mut ws,
        json!({"desktop_session":{"action":"edit","document":"note","request":id(&second),
        "ok":false,"code":"conflict","edit":"4","state":"dirty"}}),
    );
    send(
        &mut ws,
        json!({"desktop_session":{"action":"edit","document":"note","request":id(&first),
        "ok":true,"edit":"2","state":"dirty"}}),
    );
    assert!(ws.take_outbox().is_empty());
    let state = ws.shell().state().unwrap().unwrap();
    assert_eq!(state.get("text"), Some(&Data::from("second")));
    assert_eq!(state.get("retry"), Some(&Data::Bool(true)));
    // Further typing must not silently overwrite the draft that refused this edit.
    send(&mut ws, json!({"typed":true,"value":"third"}));
    send(&mut ws, json!({"note":"save"}));
    assert!(ws.take_outbox().is_empty());
    send(&mut ws, json!({"retry":true}));
    let retry = request(&mut ws, "edit");
    assert_eq!(retry.get("text"), Some(&Data::from("third")));
    assert_eq!(retry.get("edit"), Some(&Data::from("4")));
}

#[test]
fn progress_checkpoints_at_one_second_intervals_and_on_pause() {
    let mut ws = demo();
    let mut positions = Vec::new();
    for frame in (4800..=120000).step_by(4800) {
        ws.set_host(
            "session_player",
            from_json(&json!({"playing":frame<120000,"position":frame})).unwrap(),
        );
        for (name, _, msg) in ws.take_outbox() {
            assert_eq!(name, "desktop_session");
            let mut field = &msg;
            for key in ["views", "player", "state", "position"] {
                field = field.get(key).unwrap();
            }
            positions.push(field.as_f64().unwrap() as i64);
        }
    }
    assert_eq!(positions, [48000, 96000, 120000]);
}
