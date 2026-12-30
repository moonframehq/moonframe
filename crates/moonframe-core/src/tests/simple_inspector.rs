//! Use the same confined mount and control messages as a received Simple window.
use {
    super::{
        plugin_packages::{data, host, state, tell, words},
        *,
    },
    crate::{Acting, AppLayer, Input, Roots, ViewAct, ViewTree, entries::Entries},
    serde_json::json,
};

const WINDOW: &str = "received:demo#shown";
const PANEL: &str = "received:demo#shown/ui-inspector#workshop";
const VENUE: &str = "Pier 12 · North entrance";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn open(source: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    write(&copy, "main.luau", source);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "received:demo", id = "shown" } end }"#,
    );
    let roots = Roots::profile(
        root().join("app"),
        [root().join("examples/projects")],
        Some(AppLayer {
            path: root().join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        dir.path().to_owned(),
    );
    let entries = Entries::default();
    entries.add_received("demo", copy).unwrap();
    let mut ws = Workspace::open_for_window(
        entries.apply(roots),
        false,
        Some(Box::<Memory>::default()),
        Default::default(),
    );
    confined(&mut ws);
    (dir, ws)
}

fn starter() -> (tempfile::TempDir, Workspace) {
    open(&fs::read_to_string(root().join("apps/simple/templates/inspector.luau")).unwrap())
}

#[track_caller]
fn confined(ws: &mut Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    for owner in [WINDOW, PANEL] {
        assert_eq!(broken(ws, owner), "");
        ws.slot(owner).unwrap().state().unwrap().unwrap();
    }
    for (_, owner, msg) in ws.take_outbox() {
        assert!(!owner.starts_with("received:"), "{owner} sent {msg:?}");
    }
    for (owner, _) in ws.take_requests() {
        assert!(!owner.starts_with("received:"), "request from {owner}");
    }
}

fn tree(ws: &Workspace) -> ViewTree {
    ws.view_tree(PANEL, &|_| true, &|_, _| None).unwrap()
}

#[track_caller]
fn act(ws: &mut Workspace, label: &str, action: ViewAct) {
    let view = tree(ws);
    let node = view
        .nodes
        .iter()
        .find(|n| n.name == label && (n.local_message || n.role == "textbox"))
        .unwrap_or_else(|| panic!("missing {label} in {}", view.lines()));
    match ws
        .view_act(PANEL, &|_| true, &node.reference, &action)
        .unwrap()
    {
        Acting::Send { owner, action } => {
            ws.dispatch_press(&owner, &action);
        },
        Acting::Fill {
            owner,
            change: Some(msg),
            text,
            ..
        } => {
            ws.send(&owner, &owner, Input::message(&msg, &text));
        },
        _ => panic!("no action for {label}"),
    }
    confined(ws);
}

#[track_caller]
fn click(ws: &mut Workspace, label: &str) {
    act(ws, label, ViewAct::Click);
}

fn draft(ws: &mut Workspace, value: &str) {
    act(
        ws,
        "Note for the instructor",
        ViewAct::Fill(value.to_owned()),
    );
}

fn title_size(node: &Node) -> Option<crate::FontSize> {
    match node {
        Node::Text(text) if text.text == "Night photography" => text.size,
        Node::Stack(stack) => stack.children.iter().find_map(title_size),
        _ => None,
    }
}

#[test]
fn a_hidden_layer_has_a_reason_and_the_diff_matches_the_live_preview() {
    let (_dir, mut ws) = starter();
    let original = words(&ws, PANEL);
    assert!(original.contains("Workshop  /  Event"), "{original}");
    assert!(original.contains("Needs at least 320 pt"));
    assert!(!original.contains(VENUE));
    click(&mut ws, "Preview at 360 pt");
    assert!(words(&ws, PANEL).contains(VENUE));
    click(&mut ws, "Preview at 280 pt");
    click(&mut ws, "Minimum width · 240 pt");
    let edited = words(&ws, PANEL);
    assert!(
        edited.contains(VENUE) && edited.contains("320 pt → 240 pt"),
        "{edited}"
    );
    click(&mut ws, "Before");
    assert!(!words(&ws, PANEL).contains(VENUE));
    click(&mut ws, "After");
    click(&mut ws, "Inspect Title");
    let size = |ws: &Workspace| title_size(ws.slot(PANEL).unwrap().view().unwrap());
    assert_eq!(size(&ws), Some(crate::TextSize::Title.into()));
    click(&mut ws, "Size · Small");
    assert_eq!(size(&ws), Some(crate::TextSize::Small.into()));
    assert!(words(&ws, PANEL).contains("Title → Small"));
    click(&mut ws, "Review Venue · Minimum width");
    click(&mut ws, "Revert Venue · Minimum width");
    let restored = words(&ws, PANEL);
    assert!(restored.contains("Changes · 1") && !restored.contains(VENUE));
    click(&mut ws, "Undo");
    assert!(words(&ws, PANEL).contains(VENUE));
}

#[test]
fn picking_is_inert_and_layout_history_never_rewinds_the_parent() {
    let (_dir, mut ws) = starter();
    click(&mut ws, "Inspect Reserve");
    assert!(words(&ws, PANEL).contains("button  ·  #reserve"));
    assert!(words(&ws, PANEL).contains("0 reserved"));
    click(&mut ws, "Style · Outline");
    click(&mut ws, "Use");
    draft(&mut ws, "First draft");
    click(&mut ws, "Include a tripod");
    click(&mut ws, "Add seat");
    click(&mut ws, "Layer Preferences");
    click(&mut ws, "Visibility · Off");
    assert!(!tree(&ws).lines().contains("First draft"));
    click(&mut ws, "Layer Note");
    assert!(words(&ws, PANEL).contains("Hidden by Preferences"));
    click(&mut ws, "Inspect Preferences");
    click(&mut ws, "Undo");
    assert!(tree(&ws).lines().contains("First draft"));
    draft(&mut ws, "Later draft");
    click(&mut ws, "Add seat");
    click(&mut ws, "Redo");
    click(&mut ws, "Undo");
    click(&mut ws, "Undo");
    assert!(words(&ws, PANEL).contains("Changes · 0"));
    click(&mut ws, "Redo");
    assert!(words(&ws, PANEL).contains("Primary → Outline"));
    click(&mut ws, "Direction · Row");
    assert!(
        tree(&ws)
            .nodes
            .iter()
            .any(|n| n.name == "Redo" && n.disabled)
    );
    assert_eq!(state(&ws, WINDOW, "kit"), Some(true.into()));
    assert!(tree(&ws).lines().contains("Later draft"));
    assert!(words(&ws, PANEL).contains("2 reserved"));
    let history = format!("{:?}", ws.slot(PANEL).unwrap().state());
    assert!(!history.contains("draft") && !history.contains("reserved"));
}

const CUSTOM: &str = r#"
local inspector = use "ui-inspector"
return mod {
    init = function() return { private = "PRIVATE_PARENT" } end,
    update = function(state, msg)
        if type(msg) == "table" then state.event = msg else state.mode, state.event = msg, nil end
    end,
    view = function(state)
        local action = { id = "pay", kind = "button", label = "Confirm",
            to = "provider:private", command = "quit", msg = "PRIVATE_MESSAGE", source = "PRIVATE_SOURCE" }
        local root = { id = "checkout", kind = "stack", children = {
            { id = "price", kind = "text", label = "Total", minimum = 320 }, action,
        } }
        if state.mode == "swap" then
            root.children[1] = { id = "price", kind = "input", label = "Budget" }
        elseif state.mode == "duplicate" then
            action.id = "price"
        elseif state.mode == "source" then
            action.kind = "luau"
        elseif state.mode == "invalid" then
            root.gap = 999
        end
        return inspector {
            id = "workshop", root = root, selected = "price", events = state.mode ~= "readonly",
            values = { debug = "PRIVATE_EXTRA" },
        }
    end,
}
"#;

#[test]
fn a_parent_supplies_props_but_cannot_drive_the_controls() {
    let (_dir, mut ws) = open(CUSTOM);
    ws.send(WINDOW, PANEL, data(json!({"interact":true})));
    assert!(
        ws.problems()
            .iter()
            .any(|(owner, error)| { *owner == WINDOW && error.to_string().contains("is guarded") })
    );
    assert_eq!(state(&ws, PANEL, "interact"), Some(false.into()));
}

#[test]
fn custom_model_events_are_opt_in_local_and_limited_to_visible_controls() {
    let (_dir, mut ws) = open(CUSTOM);
    let revision = ws.slot(PANEL).unwrap().content_revision().unwrap();
    host(&mut ws, "unrelated", json!({"draft":"PRIVATE_HOST"}));
    assert_eq!(ws.slot(PANEL).unwrap().content_revision(), Some(revision));
    tell(&mut ws, PANEL, PANEL, json!({"action":"pay"}));
    assert_eq!(state(&ws, WINDOW, "event"), None);
    click(&mut ws, "Use");
    for msg in [
        json!({"edit":"price","key":"minimum","value":-1}),
        json!({"edit":"pay","key":"source","value":"PRIVATE_INPUT"}),
        json!({"edit":"pay","key":"variant","value":"PRIVATE_STYLE"}),
        json!({"action":"checkout"}),
        json!({"action":"price","value":"PRIVATE_VALUE"}),
        json!({"action":"missing"}),
    ] {
        tell(&mut ws, PANEL, PANEL, msg);
    }
    assert_eq!(state(&ws, WINDOW, "event"), None);
    assert!(words(&ws, PANEL).contains("Changes · 0"));
    click(&mut ws, "Layer pay");
    click(&mut ws, "Visibility · Off");
    tell(&mut ws, PANEL, PANEL, json!({"action":"pay"}));
    assert_eq!(state(&ws, WINDOW, "event"), None);
    click(&mut ws, "Undo");
    click(&mut ws, "Confirm");
    let event = data(json!({"inspector":"workshop", "action":"pay", "kind":"button"}));
    assert_eq!(state(&ws, WINDOW, "event"), Some(event));
    tell(&mut ws, WINDOW, WINDOW, json!("readonly"));
    assert!(!tree(&ws).nodes.iter().any(|n| n.name == "Use"));
    tell(&mut ws, PANEL, PANEL, json!({"interact":true}));
    tell(
        &mut ws,
        PANEL,
        PANEL,
        json!({"action":"pay","value":"PRIVATE"}),
    );
    assert_eq!(state(&ws, WINDOW, "event"), None);
    assert!(!tree(&ws).lines().contains("PRIVATE"));
    assert!(!format!("{:?}", ws.slot(PANEL).unwrap().state()).contains("PRIVATE"));
    confined(&mut ws);
}

#[test]
fn changed_schema_discards_incompatible_edits_and_bad_models_fail_closed() {
    let (_dir, mut ws) = open(CUSTOM);
    click(&mut ws, "Visibility · Off");
    tell(&mut ws, WINDOW, WINDOW, json!("swap"));
    assert!(tree(&ws).lines().contains("Budget"));
    assert!(words(&ws, PANEL).contains("Changes · 0"));
    assert!(
        tree(&ws)
            .nodes
            .iter()
            .any(|n| n.name == "Undo" && n.disabled)
    );
    for (mode, expected) in [
        ("duplicate", "unique short lowercase id"),
        ("source", "Choose stack"),
        ("invalid", "Unsupported gap"),
    ] {
        tell(&mut ws, WINDOW, WINDOW, json!(mode));
        assert!(words(&ws, PANEL).contains(expected));
        assert!(!tree(&ws).nodes.iter().any(|n| n.local_message));
        confined(&mut ws);
    }
}

const MANY: &str = r#"
local inspector = use "ui-inspector"
local children = {}
for i = 1, 63 do
    table.insert(children, { id = `layer-{i}`, kind = "text", label = `Price {i}`,
        minimum = if i % 2 == 0 then 320 else 0 })
end
return mod { view = function()
    return inspector { id = "workshop", root = { id = "menu", kind = "stack", children = children } }
end }
"#;

#[test]
fn maximum_model_keeps_bounded_history_and_handles_narrow_windows() {
    let (_dir, mut ws) = open(MANY);
    for width in [420, 720, 980] {
        tell(
            &mut ws,
            PANEL,
            PANEL,
            json!({"measured":true,"width":width}),
        );
        assert!(words(&ws, PANEL).contains("Price 63"));
        assert!(!words(&ws, PANEL).contains("Price 62"));
    }
    for n in 0..70 {
        tell(
            &mut ws,
            PANEL,
            PANEL,
            json!({"edit":"menu", "key":"padding", "value":if n % 2 == 0 { 8 } else { 4 }}),
        );
    }
    let layout = state(&ws, PANEL, "layout").unwrap();
    let Some(Data::List(past)) = layout.get("past") else {
        panic!("expected history")
    };
    assert_eq!(past.len(), 64);
    click(&mut ws, "Layer layer-62");
    click(&mut ws, "Minimum width · None");
    assert!(words(&ws, PANEL).contains("Price 62"));
}

#[test]
#[ignore = "manual release timings for selection, responsive preview and live edits"]
fn inspector_view_cost() {
    let (_dir, mut ws) = open(MANY);
    for phase in ["pick", "preview", "edit"] {
        let mut samples = Vec::new();
        for i in 0..40 {
            let message = data(match phase {
                "pick" => json!({"pick":format!("layer-{}", i + 1)}),
                "preview" => json!({"width":([360, 280][i % 2])}),
                _ => json!({"edit":"menu","key":"padding","value":([12, 4][i % 2])}),
            });
            let started = std::time::Instant::now();
            ws.send(PANEL, PANEL, message);
            samples.push(started.elapsed());
        }
        samples.sort();
        println!(
            "{phase} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        confined(&mut ws);
    }
    assert!(words(&ws, PANEL).contains("0 pt → 4 pt"));
}
