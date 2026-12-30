//! Exercise a confined copy with the actual pane builders, local input and
//! divider messages. No native desktop or media provider is installed.
use {
    super::*,
    crate::{Acting, AppLayer, Input, Pressed, Roots, Split, ViewAct, entries::Entries},
};

const WINDOW: &str = "received:desk#shown";

fn template(dir: &Path, memory: &Memory) -> Workspace {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/templates/desktop.luau");
    open(dir, memory, &fs::read_to_string(path).unwrap())
}

fn open(dir: &Path, memory: &Memory, source: &str) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let copy = dir.join("copy");
    write(&copy, "main.luau", source);
    write(
        dir,
        "main.luau",
        r#"return mod { view = function() return ui.mount { "received:desk", id = "shown" } end }"#,
    );
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        dir.to_owned(),
    );
    let entries = Entries::default();
    entries.add_received("desk", copy).unwrap();
    let mut ws = Workspace::open_for_window(
        entries.apply(roots),
        false,
        Some(Box::new(memory.clone())),
        Default::default(),
    );
    healthy(&mut ws);
    ws
}

fn healthy(ws: &mut Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(broken(ws, WINDOW), "");
    ws.slot(WINDOW).unwrap().state().unwrap().unwrap();
    for (_, owner, _) in ws.take_outbox() {
        assert!(
            !owner.starts_with("received:"),
            "outgoing message from {owner}"
        );
    }
    for (owner, _) in ws.take_requests() {
        assert!(!owner.starts_with("received:"), "request from {owner}");
    }
}

fn lines(ws: &Workspace) -> String {
    ws.view_tree(WINDOW, &|_| true, &|_, _| None)
        .unwrap()
        .lines()
}

fn button(ws: &Workspace, name: &str) -> Action {
    let tree = ws.view_tree(WINDOW, &|_| true, &|_, _| None).unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|n| n.name == name && n.local_message)
        .unwrap_or_else(|| panic!("no {name} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(WINDOW, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("no click on {name}")
    };
    assert_eq!(owner, WINDOW);
    action
}

fn click(ws: &mut Workspace, name: &str) {
    ws.dispatch(WINDOW, &button(ws, name));
    healthy(ws);
}

fn nodes(ws: &Workspace) -> Vec<&Node> {
    fn walk<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        match node {
            Node::Stack(stack) => stack.children.iter().for_each(|n| walk(n, out)),
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|p| &p.children)
                .for_each(|n| walk(n, out)),
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(WINDOW).unwrap().view().unwrap(), &mut out);
    out
}

fn field<'a>(ws: &'a Workspace, id: &str) -> &'a Input {
    nodes(ws)
        .into_iter()
        .find_map(|n| match n {
            Node::Input(input) if input.id.as_deref() == Some(id) => Some(input),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {id} in {}", lines(ws)))
}

fn edit(ws: &mut Workspace, id: &str, value: &str) {
    let msg = Input::message(field(ws, id).change.as_ref().unwrap(), value);
    ws.send(WINDOW, WINDOW, msg);
    healthy(ws);
}

fn draft(ws: &Workspace) -> &str {
    field(ws, "notes-Dusk").value.as_deref().unwrap()
}

#[test]
fn handoffs_reveal_hidden_editors_and_keep_each_colorways_draft_and_take() {
    let dir = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut ws = template(dir.path(), &memory);
    edit(&mut ws, "release", "Swell");
    edit(&mut ws, "notes-Dusk", "Keep the horizon");
    click(&mut ws, "Hide Notes");
    click(&mut ws, "Gulls");
    edit(&mut ws, "take-02", "Use the tail");
    click(&mut ws, "Storm");
    assert_eq!(field(&ws, "take-03").value.as_deref(), Some(""));
    click(&mut ws, "Gulls");
    assert!(lines(&ws).contains("Dusk · Jetty"));
    click(&mut ws, "Use on cover");
    assert!(lines(&ws).contains("Dusk · Gulls"));
    click(&mut ws, "Add to notes");
    assert!(field(&ws, "notes-Dusk").focus);
    assert!(draft(&ws).starts_with("Keep the horizon\n06:42 · Gulls"));
    assert!(draft(&ws).ends_with("Use the tail"));
    click(&mut ws, "Send proof to notes");
    assert!(draft(&ws).ends_with("Swell / Dusk / Gulls (1m 09s)"));
    click(&mut ws, "Mist");
    assert!(lines(&ws).contains("Mist · Jetty"));
    edit(&mut ws, "notes-Mist", "Try teal");
    click(&mut ws, "Maximize Notes");
    ws.flush();
    drop(ws);

    let mut ws = template(dir.path(), &memory);
    assert_eq!(field(&ws, "notes-Mist").value.as_deref(), Some("Try teal"));
    assert!(!lines(&ws).contains("Use on cover"));
    click(&mut ws, "Restore Notes");
    click(&mut ws, "Dusk");
    assert!(draft(&ws).contains("Swell / Dusk / Gulls"));
    assert!(lines(&ws).contains("Take 02 · Gulls"));
}

fn split(ws: &Workspace, direction: Direction) -> &Split {
    nodes(ws)
        .into_iter()
        .find_map(|n| match n {
            Node::Split(split) if split.direction == direction => Some(split),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no {direction:?} in {}", lines(ws)))
}

fn drag(ws: &mut Workspace, direction: Direction, sizes: [f32; 2]) {
    let Some(Action::Send { to: None, msg }) = &split(ws, direction).resize else {
        panic!("missing local divider action")
    };
    ws.send(WINDOW, WINDOW, Split::resized(msg, sizes));
    healthy(ws);
}

fn measure(ws: &mut Workspace, width: i64, height: i64) {
    let mut msg = nodes(ws)
        .into_iter()
        .find_map(|n| match n {
            Node::Stack(stack) => match &stack.measure {
                Some(Action::Send {
                    to: None,
                    msg: Data::Map(msg),
                }) => Some(msg.clone()),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    msg.insert("width".into(), width.into());
    msg.insert("height".into(), height.into());
    ws.send(WINDOW, WINDOW, Data::Map(msg));
    healthy(ws);
}

fn key(ws: &mut Workspace, key: &str) {
    let Some(Node::Stack(stack)) = ws.slot(WINDOW).unwrap().view() else {
        panic!("no desktop")
    };
    let pressed = Pressed {
        key,
        text: None,
        ctrl: true,
        alt: true,
        shift: false,
        cmd: false,
    };
    let msg = stack
        .keys
        .message(None, &pressed, false, false)
        .unwrap()
        .clone();
    ws.send(WINDOW, WINDOW, msg);
    healthy(ws);
}

#[test]
fn split_tile_maximize_and_small_windows_preserve_choices_and_dividers() {
    let dir = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut ws = template(dir.path(), &memory);
    drag(&mut ws, Direction::Row, [411., 500.]);
    drag(&mut ws, Direction::Column, [280., 330.]);
    click(&mut ws, "Focus Notes");
    key(&mut ws, "s");
    assert!(!lines(&ws).contains("Use on cover"));
    assert!(field(&ws, "notes-Dusk").focus);
    drag(&mut ws, Direction::Row, [511., 400.]);
    // The user picks Artwork, then clicks into Notes without editing.
    // The field's shortcut must use its own pane before the first change.
    key(&mut ws, "1");
    assert!(field(&ws, "release").focus);
    let input = field(&ws, "notes-Dusk");
    let (_, zoom) = input
        .keys
        .iter()
        .find(|(k, _)| k.secondary && k.alt && k.key == "enter")
        .unwrap();
    ws.send(
        WINDOW,
        WINDOW,
        Input::message(zoom, "input must stay out of layout"),
    );
    healthy(&mut ws);
    assert!(!lines(&ws).contains("Send proof to notes"));
    key(&mut ws, "j");
    assert!(lines(&ws).contains("Restore Artwork"));
    key(&mut ws, "enter");
    assert_eq!(split(&ws, Direction::Row).panes[0].size, Some(511.));
    measure(&mut ws, 390, 620);
    key(&mut ws, "2");
    assert!(field(&ws, "take-01").focus);
    assert!(lines(&ws).contains("Use on cover"));
    assert!(!lines(&ws).contains("Send proof to notes"));
    measure(&mut ws, 900, 600);
    assert!(lines(&ws).contains("Send proof to notes"));
    assert!(!lines(&ws).contains("Each colorway"));
    key(&mut ws, "t");
    assert!(lines(&ws).contains("Each colorway"));
    key(&mut ws, "k");
    key(&mut ws, "u");
    assert!(lines(&ws).contains("Show Artwork"));
    ws.flush();
    drop(ws);

    let mut ws = template(dir.path(), &memory);
    assert!(lines(&ws).contains("Show Artwork"));
    key(&mut ws, "1");
    assert_eq!(split(&ws, Direction::Row).panes[0].size, Some(411.));
    assert_eq!(split(&ws, Direction::Column).panes[1].size, Some(330.));
    assert!(!format!("{:?}", ws.slot(WINDOW).unwrap().state()).contains("input must"));
}

#[test]
fn stale_hidden_and_replayed_actions_never_append_or_send_anything() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = template(dir.path(), &Memory::default());
    let old = button(&ws, "Add to notes");
    click(&mut ws, "Storm");
    ws.dispatch(WINDOW, &old);
    assert_eq!(draft(&ws), "");
    let now = button(&ws, "Add to notes");
    assert!(!format!("{now:?}").contains("Storm"));
    click(&mut ws, "Hide Recordings");
    ws.dispatch(WINDOW, &now);
    assert_eq!(draft(&ws), "");
    click(&mut ws, "Show Recordings");
    let fresh = button(&ws, "Add to notes");
    ws.dispatch(WINDOW, &fresh);
    ws.dispatch(WINDOW, &fresh);
    healthy(&mut ws);
    assert_eq!(draft(&ws).matches("Storm").count(), 1);
}

const BUILDERS: &str = r#"
local desktop = use "desktop-workspace"
local model = use "desktop-workspace-model" {}
local function props(s)
    return {
        id = "tools", state = s.layout,
        objects = { item = { revision = 1, value = "Private projection" } },
        actions = { copy = { from = "a", object = "item", target = "b" } },
        panes = {
            { id = "a", read = { "item" }, view = function(ctx)
                assert(ctx.objects.item == "Private projection" and ctx.actions.copy)
                return ui.button { `A {s.a}`, msg = "a" }
            end },
            { id = "b", view = function(ctx)
                assert(ctx.objects.item == nil and ctx.actions.copy == nil)
                return ui.button { `B {s.b}`, msg = "b" }
            end },
            { id = "c", view = function() error("hidden pane built") end },
        },
    }
end
return mod {
    init = function() return { a = 0, b = 0, layout = { hidden = { c = true } } } end,
    update = function(s, msg)
        if msg == "a" or msg == "b" then
            s[msg] += 1
        elseif model.update(props(s), msg) then
            error("accepted invalid route")
        end
    end,
    view = function(s) return desktop(props(s)) end,
}
"#;

#[test]
fn arbitrary_builders_keep_independent_state_and_only_get_declared_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = open(dir.path(), &Memory::default(), BUILDERS);
    click(&mut ws, "A 0");
    click(&mut ws, "B 0");
    click(&mut ws, "Maximize b");
    click(&mut ws, "B 1");
    click(&mut ws, "Restore b");
    assert!(lines(&ws).contains("A 1") && lines(&ws).contains("B 2"));
    ws.send(
        WINDOW,
        WINDOW,
        Data::map([
            ("desktop", "tools".into()),
            ("op", "action".into()),
            ("pane", "b".into()),
            ("name", "copy".into()),
            ("revision", 1.into()),
            ("sequence", 0.into()),
        ]),
    );
    healthy(&mut ws);
    assert!(!format!("{:?}", ws.slot(WINDOW).unwrap().state()).contains("Private projection"));
    let revision = ws.slot(WINDOW).unwrap().content_revision().unwrap();
    ws.set_host("media", Data::map([("playing", true.into())]));
    assert_eq!(ws.slot(WINDOW).unwrap().content_revision(), Some(revision));
}

/// Run in release with --ignored --nocapture. Time the real window update
/// and Luau rebuild, excluding lookup in the accessibility tree.
#[test]
#[ignore = "timing"]
fn desktop_arrange_cost() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = template(dir.path(), &Memory::default());
    let split = button(&ws, "Split");
    let tile = button(&ws, "Tile");
    let mut samples = Vec::new();
    for _ in 0..100 {
        for action in [&split, &tile] {
            let start = std::time::Instant::now();
            ws.dispatch(WINDOW, action);
            samples.push(start.elapsed());
        }
    }
    healthy(&mut ws);
    assert!(lines(&ws).contains("Send proof to notes"));
    assert!(lines(&ws).contains("Each colorway"));
    samples.sort_unstable();
    eprintln!(
        "Desktop split/tile median {:?}, p95 {:?}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}
