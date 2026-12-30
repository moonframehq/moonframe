//! A window built out of record-views. Use the controls in the actual table,
//! board and inspector, including the input messages the host sends.
use {
    super::*,
    crate::{Acting, Input, ViewAct, ViewTree},
};

const RECORDS: &str = "window-1#shown/record-views#leads";

const WINDOW: &str = r#"
local records = use "record-views"
return mod {
    init = function(previous) return previous or {} end,
    update = function(state, msg)
        if msg == "toggle" then state.hidden = not state.hidden end
    end,
    view = function(state)
        if state.hidden then return ui.text "Hidden" end
        return records {
            id = "leads", title = "Leads", group_by = "stage",
            fields = {
                { key = "name", label = "Company" },
                { key = "stage", label = "Stage", options = { "New lead", "Trial", "Won" } },
                { key = "amount", label = "Amount", kind = "number" },
                { key = "called", label = "Called", kind = "check" },
                { key = "notes", label = "Notes", kind = "notes" },
            },
            rows = {
                { id = "oak", name = "Oak", stage = "Trial", amount = 240 },
                { id = "r1", name = "Pine", stage = "New lead", called = false },
            },
        }
    end,
}
"#;

fn window() -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(user.path(), "mods/window-1/main.luau", WINDOW);
    user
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
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(RECORDS, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.local_message
                && (node.name == label || node.name.starts_with(&format!("{label} ")))
        })
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(RECORDS, &|_| true, &node.reference, &ViewAct::Click)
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
        RECORDS,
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
    ws.slot(RECORDS).unwrap().state().unwrap().unwrap()
}

fn row(ws: &Workspace, id: &str) -> Data {
    let state = state(ws);
    let Some(Data::List(rows)) = state.get("rows") else {
        panic!("{state:?}")
    };
    rows.iter()
        .find(|row| row.get("id").and_then(Data::as_str) == Some(id))
        .unwrap_or_else(|| panic!("no {id} in {rows:?}"))
        .clone()
}

#[test]
fn long_notes_keep_their_full_text_but_bound_each_view_preview() {
    let dir = window();
    let mut ws = open(dir.path(), &Memory::default());
    let note = format!("Start {} end", "🌲".repeat(5000));
    click(&mut ws, "Oak");
    fill(&mut ws, "Notes", &note);
    click(&mut ws, "Close");
    for view in ["List", "Board", "Table"] {
        click(&mut ws, view);
        let lines = ws.drawn_text(&crate::TextOf::Mod(RECORDS.into())).unwrap();
        assert!(
            lines.contains("Start 🌲") && !lines.contains(" end"),
            "{view}: {lines}"
        );
        assert_eq!(
            row(&ws, "oak").get("notes").and_then(Data::as_str),
            Some(note.as_str())
        );
    }
    click(&mut ws, "Oak");
    // The accessibility tree also shortens long values. Inspect the actual field.
    fn notes(node: &Node) -> Option<&str> {
        match node {
            Node::Stack(stack) => stack.children.iter().find_map(notes),
            Node::Input(input) if input.multiline => input.value.as_deref(),
            _ => None,
        }
    }
    let editor = ws.slot(RECORDS).unwrap().view().unwrap();
    assert_eq!(notes(editor).map(str::len), Some(note.len()));
    assert!(notes(editor).is_some_and(|text| text == note));
}

#[test]
fn inspector_edits_reach_every_view() {
    let dir = window();
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Oak");
    fill(&mut ws, "Company", "Oak & Co");
    fill(&mut ws, "Notes", "Renewal [May]");
    fill(&mut ws, "Amount", "-");
    assert!(tree(&ws).lines().contains("Enter a number"));
    assert_eq!(row(&ws, "oak").get("amount"), Some(&Data::Integer(240)));
    fill(&mut ws, "Amount", "328.5");
    click(&mut ws, "Called");
    click(&mut ws, "Won");
    let oak = row(&ws, "oak");
    assert_eq!(oak.get("amount").and_then(Data::as_f64), Some(328.5));
    assert_eq!(oak.get("called"), Some(&Data::Bool(true)));
    assert_eq!(oak.get("stage"), Some(&"Won".into()));
    click(&mut ws, "List");
    assert_eq!(state(&ws).get("selected"), Some(&"oak".into()));
    click(&mut ws, "Close");
    click(&mut ws, "Oak & Co");
    assert!(tree(&ws).lines().contains("Renewal [May]"));
    click(&mut ws, "Close");
    click(&mut ws, "Board");
    let board = tree(&ws).lines();
    assert!(
        board.find("Won").unwrap() < board.find("Oak & Co").unwrap(),
        "{board}"
    );
    click(&mut ws, "Oak & Co");
    click(&mut ws, "Trial");
    click(&mut ws, "Close");
    click(&mut ws, "Table");
    let table = tree(&ws).lines();
    assert!(table.contains("Oak & Co Trial 328.5 Yes"), "{table}");
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != RECORDS));
}

#[test]
fn filtering_and_moving_cards_keep_the_original_ids() {
    let dir = window();
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Oak");
    fill(&mut ws, "Notes", "Renewal [May]");
    fill(&mut ws, "Filter records", "[mAY]");
    for view in ["List", "Board"] {
        click(&mut ws, view);
        let text = tree(&ws).lines();
        assert!(text.contains("Oak") && !text.contains("Pine"), "{text}");
    }
    // Over a column and leaving it never write the choice, only a drop does.
    let drag = |ws: &mut Workspace, phase: &str, collection: &str| {
        let carry = Data::map([("collection", collection.into()), ("record", "oak".into())]);
        ws.send(
            RECORDS,
            RECORDS,
            Data::map([
                ("column", "Won".into()),
                ("phase", phase.into()),
                ("carry", carry),
            ]),
        );
    };
    drag(&mut ws, "over", "leads");
    drag(&mut ws, "leave", "leads");
    drag(&mut ws, "drop", "other");
    assert_eq!(row(&ws, "oak").get("stage"), Some(&"Trial".into()));
    drag(&mut ws, "drop", "leads");
    assert_eq!(row(&ws, "oak").get("stage"), Some(&"Won".into()));
    fill(&mut ws, "Filter records", "missing");
    let text = tree(&ws).lines();
    assert!(
        text.contains("No matching records") && !text.contains("Oak"),
        "{text}"
    );
    click(&mut ws, "Clear filter");
    click(&mut ws, "Pine");
    // Late inputs carry their old id, and id itself is never an editable key.
    for (id, key) in [("oak", "name"), ("r1", "id")] {
        ws.send(
            RECORDS,
            RECORDS,
            Data::map([
                ("record", id.into()),
                ("edit", key.into()),
                ("value", "wrong".into()),
            ]),
        );
    }
    assert_eq!(row(&ws, "r1").get("name"), Some(&"Pine".into()));
    assert_eq!(row(&ws, "oak").get("name"), Some(&"Oak".into()));
    click(&mut ws, "Close");
    click(&mut ws, "Table");
    assert!(tree(&ws).lines().contains("Oak Won"));
}

#[test]
fn edits_survive_remount_reload_and_a_new_workspace_even_after_deleting_all_rows() {
    let dir = window();
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Board");
    click(&mut ws, "Add record");
    let id = state(&ws)
        .get("selected")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!matches!(id.as_str(), "oak" | "r1"));
    fill(&mut ws, "Company", "Cedar");
    assert_eq!(row(&ws, &id).get("stage"), Some(&"New lead".into()));
    click(&mut ws, "Trial");
    click(&mut ws, "Close");
    let cedar = row(&ws, &id);
    let toggle = |ws: &mut Workspace| ws.send("window-1#shown", "window-1#shown", "toggle".into());
    toggle(&mut ws);
    assert!(ws.slot(RECORDS).is_none());
    toggle(&mut ws);
    assert_eq!(row(&ws, &id), cedar);

    // Editing window source may change the seed and remove a field. It must
    // not replace the collection or discard the values of hidden fields.
    let source = WINDOW.replace("Oak", "Replacement").replace(
        r#"{ key = "amount", label = "Amount", kind = "number" },"#,
        "",
    );
    write(dir.path(), "mods/window-1/main.luau", &source);
    ws.reload();
    assert_eq!(row(&ws, "oak").get("amount"), Some(&Data::Integer(240)));
    assert_eq!(row(&ws, &id), cedar);
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    assert_eq!(row(&ws, &id), cedar);
    click(&mut ws, "Table");
    click(&mut ws, "Cedar");
    click(&mut ws, "Delete…");
    click(&mut ws, "Cancel");
    assert_eq!(row(&ws, &id), cedar);
    click(&mut ws, "Close");
    for name in ["Oak", "Pine", "Cedar"] {
        click(&mut ws, name);
        click(&mut ws, "Delete…");
        click(&mut ws, "Delete record");
    }
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    let text = tree(&ws).lines();
    assert!(
        text.contains("No records yet") && !text.contains("Replacement"),
        "{text}"
    );
    click(&mut ws, "New");
    let state = state(&ws);
    let fresh = state.get("selected").unwrap().as_str().unwrap();
    assert!(fresh != id && fresh != "r1");
    fill(&mut ws, "Company", "Maple");
    assert_eq!(row(&ws, fresh).get("name"), Some(&"Maple".into()));
}

#[test]
fn missing_choices_stay_reachable_and_a_narrow_inspector_returns_to_the_board() {
    let dir = window();
    let source = WINDOW
        .replace(
            r#"id = "leads", title = "Leads""#,
            r#"id = "leads", view = "board""#,
        )
        .replace(
            r#"{ "New lead", "Trial", "Won" }"#,
            r#"{ "New lead", "Won" }"#,
        )
        .replace(r#"id = "oak", "#, "");
    write(dir.path(), "mods/window-1/main.luau", &source);
    let mut ws = open(dir.path(), &Memory::default());
    ws.send(
        RECORDS,
        RECORDS,
        Data::map([("measured", true.into()), ("width", Data::Integer(420))]),
    );
    let board = tree(&ws).lines();
    assert!(
        board.contains("Unassigned") && board.contains("Oak"),
        "{board}"
    );
    click(&mut ws, "Oak");
    let inspector = tree(&ws).lines();
    assert!(
        inspector.contains("Trial") && !inspector.contains("Pine"),
        "{inspector}"
    );
    click(&mut ws, "Won");
    click(&mut ws, "Close");
    let board = tree(&ws).lines();
    assert!(
        board.contains("Pine") && !board.contains("Unassigned"),
        "{board}"
    );
    assert_eq!(row(&ws, "r1").get("name"), Some(&"Pine".into()));
}

#[test]
#[ignore = "manual timing for view switches and live filters"]
fn records_view_cost() {
    let dir = window();
    let source = r#"
        local records = use "record-views"
        local rows = {}
        for index = 1, 200 do
            rows[index] = { title = `Sample {index}`, status = if index % 2 == 0 then "Done" else "Doing" }
        end
        return mod { view = function() return records { id = "leads", rows = rows } end }
    "#;
    write(dir.path(), "mods/window-1/main.luau", source);
    let mut ws = open(dir.path(), &Memory::default());
    for view in ["list", "board", "table"] {
        let switch = Data::map([("view", view.into())]);
        let started = std::time::Instant::now();
        ws.send(RECORDS, RECORDS, switch);
        let switched = started.elapsed();
        let mut samples = Vec::new();
        for query in [
            "s",
            "sa",
            "sam",
            "sample",
            "sample 1",
            "sample 17",
            "sample 1",
            "",
        ] {
            let filter = Data::map([("filter", true.into()), ("value", query.into())]);
            let started = std::time::Instant::now();
            ws.send(RECORDS, RECORDS, filter);
            samples.push(started.elapsed());
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        samples.sort();
        println!(
            "{view} switch {switched:?}, median filter {:?}",
            samples[samples.len() / 2]
        );
    }
}
