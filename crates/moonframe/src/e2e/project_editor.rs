//! Simple's project editor (`examples/plugins/project-editor/mods/project-editor`), typed in
//! as a user does, with the `projects` provider's side played by the test.

use {
    super::*,
    moonframe_core::Data,
    serde_json::{Value, json},
    std::path::PathBuf,
};

const EDITOR: &str = "project-editor#p";
const SHELL: &str = r#"
return mod {
	init = function() return { log = "" } end,
	view = function(state, app)
		return shell(state, ui.mount { "project-editor", id = "p", props = { path = "/p", file = "a.rs", terminal = false } })
	end,
}"#;

fn copy(from: PathBuf, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

fn open_project(cx: &mut TestAppContext) -> Window<'_> {
    let dir = folder(SHELL);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let components = dir.path().join("components");
    std::fs::remove_file(&components).unwrap();
    copy(root.join("app/components"), &components);
    copy(root.join("examples/projects/components"), &components);
    // The read-only view needs colours of that app's stylesheet.
    std::fs::remove_file(components.join("code.luau")).unwrap();
    std::fs::write(
        components.join("code.luau"),
        "return component { title = 'Code', example = {}, build = function() return ui.text '' end }",
    )
    .unwrap();
    copy(
        root.join("examples/plugins/project-editor/mods/project-editor"),
        &dir.path().join("mods/project-editor"),
    );
    let mut window = open_in(cx, dir);
    answers(&mut window, &json!({ "viewing": "v1" }));
    reads(&mut window, "one\n", "v1");
    window
}

/// The provider publishes `a.rs` as `text`.
fn reads(window: &mut Window<'_>, text: &str, version: &str) {
    let data = json!({ "available": true, "projects": [],
        "views": { "v1": { "path": "/p", "files": [], "dirs": { "": ["fa.rs", "fb.rs"] },
            "file": { "path": "a.rs", "lines": [], "text": text, "version": version } } } });
    let data = moonframe_providers::from_json(&data).unwrap();
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.published("projects", data, cx));
    window.settle();
}

fn answers(window: &mut Window<'_>, answer: &Value) {
    let answer = moonframe_providers::from_json(answer).unwrap();
    let app = window.app.clone();
    app.update(window.cx, |app, cx| {
        app.workspace.send("provider:projects", EDITOR, answer);
        cx.notify();
    });
    window.settle();
}

/// What is typed in `a.rs` and not saved, as the editor keeps it.
fn draft(window: &mut Window<'_>) -> Value {
    let app = window.app.clone();
    let state = app.read_with(window.cx, |app, _| {
        let slot = app.workspace.slot(EDITOR).expect("the editor is mounted");
        slot.state().unwrap().unwrap_or(Data::Nil)
    });
    moonframe_providers::to_json(&state)["drafts"]["a.rs"].clone()
}

/// Clicks in the text, under the bar, then types.
fn type_in(window: &mut Window<'_>, text: &str) {
    let bar = window.bounds("editor-bar");
    window.click_at(point(bar.left() + px(200.), bar.bottom() + px(80.)));
    window.typed(text);
}

#[gpui_kit::test]
fn typing_is_kept_until_the_save_lands(cx: &mut TestAppContext) {
    let mut window = open_project(cx);
    type_in(&mut window, "two");
    assert_eq!(
        draft(&mut window),
        json!({ "text": "one\ntwo", "base": "v1" })
    );
    window.keys("secondary-s");
    assert_eq!(draft(&mut window)["sent"], "one\ntwo");
    // Typed on before the answer: only what was sent is saved.
    window.typed("!");
    reads(&mut window, "one\ntwo", "v2");
    answers(
        &mut window,
        &json!({ "saved": "a.rs", "id": 1, "ok": true, "version": "v2" }),
    );
    assert_eq!(draft(&mut window)["text"], "one\ntwo!");
    assert_eq!(draft(&mut window)["base"], "v2");
    assert!(!window.shows("editor-conflict"));
    window.keys("secondary-s");
    reads(&mut window, "one\ntwo!", "v3");
    answers(
        &mut window,
        &json!({ "saved": "a.rs", "id": 2, "ok": true, "version": "v3" }),
    );
    assert_eq!(draft(&mut window), Value::Null);
    // The caret stayed where it was.
    window.typed("?");
    assert_eq!(draft(&mut window)["text"], "one\ntwo!?");
}

#[gpui_kit::test]
fn what_the_agent_writes_shows_and_never_replaces_what_is_typed(cx: &mut TestAppContext) {
    let mut window = open_project(cx);
    // Nothing typed: the agent's version is simply there.
    reads(&mut window, "agent\n", "v2");
    type_in(&mut window, "me");
    assert_eq!(draft(&mut window)["text"], "agent\nme");
    assert!(!window.shows("editor-conflict"));
    reads(&mut window, "agent again\n", "v3");
    assert!(window.shows("editor-conflict"));
    assert_eq!(draft(&mut window)["text"], "agent\nme");
    answers(&mut window, &json!({ "theirs": "a.rs" }));
    assert_eq!(draft(&mut window), Value::Null);
    assert!(!window.shows("editor-conflict"));
    type_in(&mut window, "me");
    assert_eq!(draft(&mut window)["text"], "agent again\nme");
}

#[gpui_kit::test]
fn tab_indents_as_the_language_does(cx: &mut TestAppContext) {
    let mut window = open_project(cx);
    type_in(&mut window, "");
    window.keys("tab");
    assert_eq!(draft(&mut window)["text"], "one\n    ");
}

#[gpui_kit::test]
fn picking_another_file_saves_the_one_left(cx: &mut TestAppContext) {
    let mut window = open_project(cx);
    type_in(&mut window, "two");
    answers(&mut window, &json!({ "pick": "b.rs" }));
    assert_eq!(draft(&mut window)["sent"], "one\ntwo");
}

#[gpui_kit::test]
fn saving_again_before_the_answer_loses_nothing(cx: &mut TestAppContext) {
    let mut window = open_project(cx);
    type_in(&mut window, "two");
    window.keys("secondary-s");
    window.typed("!");
    window.keys("secondary-s");
    // The first save is still under way: the second waits for its answer.
    assert_eq!(draft(&mut window)["sent"], "one\ntwo");
    assert_eq!(draft(&mut window)["again"], true);
    reads(&mut window, "one\ntwo", "v2");
    let ok = |id: u32, version: &str| json!({ "saved": "a.rs", "id": id, "ok": true, "version": version });
    answers(&mut window, &ok(1, "v2"));
    let now = draft(&mut window);
    assert_eq!(
        (&now["sent"], &now["base"]),
        (&json!("one\ntwo!"), &json!("v2"))
    );
    // An answer to another save changes nothing.
    answers(&mut window, &ok(1, "v9"));
    assert_eq!(draft(&mut window), now);
    reads(&mut window, "one\ntwo!", "v3");
    answers(&mut window, &ok(2, "v3"));
    assert_eq!(draft(&mut window), Value::Null);
}
