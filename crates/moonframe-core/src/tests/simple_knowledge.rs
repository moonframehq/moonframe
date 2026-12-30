//! Exercise an ordinary generated window through the notebook's own controls.
use {
    super::*,
    crate::{Acting, Input, ViewAct, ViewTree},
};

const OWNER: &str = "window-1#shown";
const BOOK: &str = "window-1#shown/knowledge-base#field";
const SEARCH: &str = "Search notes or #tags";
const BODY: &str = "Write in Markdown…";
const NOTES: &str = r#"
local notes = {
    { title = "Walk", body = "Meet [[Ada|A]] at [[Pier]]. #Birds\n- [ ] Bring binoculars\n- [x] Lunch" },
    { title = "Ada", body = "Studies gulls. #birds #coast" },
    { title = "Swifts", body = "`[[Ada]] #coast`\n```\n[[Pier]]\n- [ ] Example\n```" },
}
"#;

fn window(notes: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(
        dir.path(),
        "mods/window-1/main.luau",
        &format!(
            r#"
local notebook = use "knowledge-base"
{notes}
return mod {{
    init = function() return {{}} end,
    update = function(state, msg) state.hidden = msg == "hide" end,
    view = function(state)
        if state.hidden then return ui.text "Hidden" end
        return notebook {{ id = "field", title = "Birding", notes = notes }}
    end,
}}
"#
        ),
    );
    dir
}

fn open(user: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        user.to_owned(),
    );
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    day(&mut ws, "2026-12-29");
    ws
}

fn day(ws: &mut Workspace, today: &str) {
    ws.set_host("clock", Data::map([("today", today.into())]));
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(BOOK, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .rev()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(BOOK, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    ws.dispatch(&owner, &action);
}

fn fill(ws: &mut Workspace, label: &str, value: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox" && node.name == label)
        .unwrap_or_else(|| panic!("no input {label} in {}", tree.lines()));
    let Ok(Acting::Fill {
        owner,
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        BOOK,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("{label} takes no text")
    };
    ws.send(&owner, &owner, Input::message(&msg, &text));
}

fn state(ws: &Workspace) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(BOOK).unwrap().state().unwrap().unwrap()
}

fn list<'a>(parent: &'a Data, key: &str) -> &'a [Data] {
    let Some(Data::List(items)) = parent.get(key) else {
        panic!("no {key} in {parent:?}")
    };
    items
}

fn body(ws: &Workspace, title: &str) -> String {
    let state = state(ws);
    let active = state.get("active").unwrap().as_f64().unwrap() as usize;
    let vault = &list(&state, "vaults")[active - 1];
    let note = list(vault, "notes")
        .iter()
        .find(|n| n.get("title").and_then(Data::as_str) == Some(title))
        .unwrap();
    note.get("body").unwrap().as_str().unwrap().to_owned()
}

#[test]
fn aliases_follow_atomic_renames_and_code_is_literal() {
    let user = window(NOTES);
    let mut ws = open(user.path(), &Memory::default());
    click(&mut ws, "Ada");
    let text = tree(&ws).lines();
    assert!(text.contains("Backlinks · 1"), "{text}");
    click(&mut ws, "Rename note");
    fill(&mut ws, "Note title", " WALK ");
    click(&mut ws, "Rename");
    assert!(tree(&ws).lines().contains("already exists"));
    fill(&mut ws, "Note title", "A. 50%");
    click(&mut ws, "Rename");
    assert!(body(&ws, "Walk").contains("[[A. 50%|A]]"));
    assert!(body(&ws, "Swifts").contains("`[[Ada]]"));
    click(&mut ws, "Walk");
    click(&mut ws, "Pier");
    click(&mut ws, "Create");
    fill(&mut ws, BODY, "On the #coast");
    assert!(tree(&ws).lines().contains("Backlinks · 1"));
    click(&mut ws, "Walk");
    click(&mut ws, "Preview");
    assert!(tree(&ws).lines().contains("Edit"));
}

#[test]
fn journal_rolls_over_and_briefing_completes_real_tasks() {
    let user = window(NOTES);
    let mut ws = open(user.path(), &Memory::default());
    click(&mut ws, "Briefing");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Open tasks · 1") && text.contains("Missing notes · 1"),
        "{text}"
    );
    click(&mut ws, "Complete task");
    assert!(body(&ws, "Walk").contains("- [x] Bring binoculars"));
    assert!(!tree(&ws).lines().contains("Open tasks ·"));
    click(&mut ws, "Today");
    fill(&mut ws, BODY, "[[Walk]] #dawn");
    click(&mut ws, "Today");
    assert_eq!(body(&ws, "2026-12-29"), "[[Walk]] #dawn");
    day(&mut ws, "2026-12-30");
    click(&mut ws, "Today");
    assert_eq!(body(&ws, "2026-12-30"), "");
    fill(&mut ws, SEARCH, "is:journal");
    assert!(tree(&ws).lines().contains("2 of 5"));
}

#[test]
fn saved_search_tracks_edits_and_survives_remount_and_restart() {
    let user = window(NOTES);
    let memory = Memory::default();
    let mut ws = open(user.path(), &memory);
    click(&mut ws, "#birds");
    assert!(tree(&ws).lines().contains("2 of 3"));
    fill(&mut ws, SEARCH, "GULL #coast");
    assert!(tree(&ws).lines().contains("1 of 3"));
    click(&mut ws, "Save view");
    click(&mut ws, "GULL #coast");
    fill(&mut ws, BODY, "Gulls on the #coast");
    assert!(tree(&ws).lines().contains("2 of 3"));
    ws.send(OWNER, OWNER, "hide".into());
    assert!(ws.slot(BOOK).is_none());
    ws.send(OWNER, OWNER, "show".into());
    assert_eq!(body(&ws, "Walk"), "Gulls on the #coast");
    click(&mut ws, "New note");
    fill(&mut ws, "Note title", "Marsh");
    click(&mut ws, "Create");
    fill(&mut ws, BODY, "#coastline gull");
    ws.flush();
    drop(ws);
    let mut ws = open(user.path(), &memory);
    click(&mut ws, "Views");
    click(&mut ws, "GULL #coast");
    assert!(tree(&ws).lines().contains("2 of 4"));
    click(&mut ws, "Views");
    click(&mut ws, "Remove saved view");
    assert!(!format!("{:?}", state(&ws)).contains("GULL"));
}

#[test]
fn vaults_are_isolated_and_a_generated_parent_cannot_drive_the_editor() {
    let user = window(NOTES);
    let memory = Memory::default();
    let mut ws = open(user.path(), &memory);
    fill(&mut ws, BODY, "Confidential notes [[Ada]]");
    fill(&mut ws, SEARCH, "unsaved query");
    assert!(!format!("{:?}", state(&ws)).contains("unsaved query"));
    click(&mut ws, "Switch vault");
    click(&mut ws, "New vault");
    fill(&mut ws, "Vault name", "Lab");
    click(&mut ws, "Create");
    click(&mut ws, "New note");
    fill(&mut ws, "Note title", "Ada");
    click(&mut ws, "Create");
    fill(
        &mut ws,
        BODY,
        "[[Walk]] [test](https://example.org/) ![local](/tmp/demo)",
    );
    click(&mut ws, "Preview");
    let text = tree(&ws).lines();
    assert!(
        !text.contains("Confidential")
            && !text.contains("Backlinks")
            && !text.contains("unsaved query"),
        "{text}"
    );
    ws.send(
        BOOK,
        BOOK,
        Data::map([
            ("link", Data::Integer(4)),
            ("url", "https://example.org/".into()),
        ]),
    );
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != BOOK));
    ws.flush();
    drop(ws);
    let mut ws = open(user.path(), &memory);
    assert!(!tree(&ws).lines().contains("Confidential"));
    click(&mut ws, "Switch vault");
    click(&mut ws, "Birding");
    assert_eq!(body(&ws, "Walk"), "Confidential notes [[Ada]]");
    let before = state(&ws);
    ws.send(OWNER, BOOK, "new".into());
    assert!(
        ws.problems()
            .iter()
            .any(|(who, err)| *who == OWNER && err.to_string().contains("guarded"))
    );
    assert_eq!(ws.slot(BOOK).unwrap().state().unwrap().unwrap(), before);
}

#[test]
fn oversized_text_and_partial_renames_never_replace_the_last_valid_notes() {
    let user = window(NOTES);
    let mut ws = open(user.path(), &Memory::default());
    let full = format!("[[Ada]]{}", "a".repeat(32761));
    fill(&mut ws, BODY, &full);
    fill(&mut ws, BODY, &format!("{full}b"));
    assert!(tree(&ws).lines().contains("Unsaved"));
    click(&mut ws, "Revert");
    assert_eq!(body(&ws, "Walk"), full);
    click(&mut ws, "Ada");
    click(&mut ws, "Rename note");
    fill(&mut ws, "Note title", "Ada Lovelace");
    click(&mut ws, "Rename");
    assert!(tree(&ws).lines().contains("linked note exceed"));
    assert_eq!(body(&ws, "Walk"), full);
    click(&mut ws, "Cancel");
    click(&mut ws, "Delete note");
    click(&mut ws, "Keep");
    assert!(body(&ws, "Ada").contains("Studies"));
    click(&mut ws, "Delete note");
    click(&mut ws, "Delete permanently");
    click(&mut ws, "Briefing");
    assert!(tree(&ws).lines().contains("Missing notes · 1"));
}

const MANY: &str = r#"
local notes = {}
for i = 1, 400 do
    notes[i] = { title = `Survey {i}`, body = `[[Survey {i % 400 + 1}]] #coast\n- [ ] Observe {i}\n` .. string.rep("gull ", 180) }
end
"#;

#[test]
fn large_vault_draws_only_a_window_and_reaches_the_last_note() {
    let user = window(MANY);
    let mut ws = open(user.path(), &Memory::default());
    ws.set_list_window(BOOK, "knowledge-notes", crate::ListWindow {
        start: 380,
        len: 20,
    });
    let text = tree(&ws).lines();
    assert!(
        text.contains("Survey 385") && !text.contains("Survey 112"),
        "{text}"
    );
    click(&mut ws, "Survey 385");
    assert!(tree(&ws).lines().contains("Survey 384"));
    click(&mut ws, "Briefing");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Open tasks · 400") && !text.contains("Observe 101"),
        "{text}"
    );
    ws.set_list_window(BOOK, "knowledge-notes", crate::ListWindow {
        start: 0,
        len: 20,
    });
    fill(&mut ws, SEARCH, "is:open #coast 400");
    assert!(tree(&ws).lines().contains("2 of 400"));
    click(&mut ws, "New note");
    fill(&mut ws, "Note title", "Too many");
    click(&mut ws, "Create");
    assert!(tree(&ws).lines().contains("reached 400 notes"));
}

#[test]
#[ignore = "manual timing of workspace updates, including the rendered view"]
fn notebook_cost() {
    let user = window(MANY);
    let mut ws = open(user.path(), &Memory::default());
    ws.set_list_window(BOOK, "knowledge-notes", crate::ListWindow {
        start: 0,
        len: 20,
    });
    let mut edits = Vec::new();
    let mut filters = Vec::new();
    for i in 0..30 {
        for query in ["#coast 399", ""] {
            let msg = Data::map([("search", true.into()), ("value", query.into())]);
            let start = std::time::Instant::now();
            ws.send(BOOK, BOOK, msg);
            filters.push(start.elapsed());
        }
        let msg = Data::map([
            ("body", Data::Integer(1)),
            ("session", state(&ws).get("session").unwrap().clone()),
            (
                "value",
                format!("[[Survey 2]] #coast\n- [ ] Observe {i}").into(),
            ),
        ]);
        let start = std::time::Instant::now();
        ws.send(BOOK, BOOK, msg);
        edits.push(start.elapsed());
    }
    assert!(body(&ws, "Survey 1").ends_with("Observe 29"));
    edits.sort();
    filters.sort();
    println!(
        "400 notes / 20 visible, median search {:?}, edit {:?}",
        filters[filters.len() / 2],
        edits[edits.len() / 2]
    );
}

#[test]
fn compact_empty_notebook_creates_follows_and_reindexes_without_stale_edits() {
    let user = window("local notes = {}");
    let mut ws = open(user.path(), &Memory::default());
    ws.send(
        BOOK,
        BOOK,
        Data::map([("measured", true.into()), ("width", Data::Integer(390))]),
    );
    assert!(!tree(&ws).lines().contains(SEARCH));
    click(&mut ws, "New note");
    fill(&mut ws, "Note title", "Index");
    click(&mut ws, "Create");
    fill(&mut ws, BODY, "See [[Dune|shore]] #sand");
    let session = state(&ws).get("session").unwrap().clone();
    click(&mut ws, "Preview");
    ws.send(
        BOOK,
        BOOK,
        Data::map([("link", Data::Integer(1)), ("url", "note:1".into())]),
    );
    click(&mut ws, "Create");
    fill(&mut ws, BODY, "[[Index]] #sand");
    click(&mut ws, "Star note");
    click(&mut ws, "Library");
    click(&mut ws, "Views");
    click(&mut ws, "Starred");
    assert!(tree(&ws).lines().contains("1 of 2"));
    click(&mut ws, "Dune");
    click(&mut ws, "Index");
    ws.send(
        BOOK,
        BOOK,
        Data::map([
            ("body", Data::Integer(1)),
            ("session", session),
            ("value", "outdated input".into()),
        ]),
    );
    assert_eq!(body(&ws, "Index"), "See [[Dune|shore]] #sand");
    fill(&mut ws, BODY, "#water");
    click(&mut ws, "Dune");
    assert!(!tree(&ws).lines().contains("Backlinks ·"));
    click(&mut ws, "#sand");
    assert!(tree(&ws).lines().contains("1 of 2"));
}
