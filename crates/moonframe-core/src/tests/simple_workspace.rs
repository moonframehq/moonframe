//! A Simple window keeps the user's layout alongside its own state. Exercise
//! the same click targets and divider messages the host draws.
use {
    super::*,
    crate::{
        AppLayer, Roots, Split,
        view_access::{Acting, ViewAct, ViewTree},
    },
};

const WINDOW: &str = "window-1#shown";
const SOURCE: &str = r#"
local workspace = use "app-workspace"
return mod {
  init = function(previous)
    return previous or { layout = {}, count = 0 }
  end,
  update = function(state, msg)
    if type(msg) == "table" and msg.workspace then
      state.layout[msg.workspace] = msg
    elseif msg == "add" then
      state.count += 1
    elseif msg == "swap" then
      state.swapped = not state.swapped
    elseif msg == "hide" then
      state.hidden = not state.hidden
    elseif msg == "notes" then
      state.notes = not state.notes
    end
  end,
  view = function(state)
    local files = { id = "files", size = 180, fixed = true, min = 100, max = 320,
      view = ui.column {
        ui.button { "Swap", msg = "swap" }, ui.button { "Toggle preview", msg = "hide" },
        ui.button { "Toggle notes", msg = "notes" },
      },
    }
    local tools = { id = "tools", column = {
      { id = "editor", tabs = {
        { id = "first", title = "Draft", view = ui.button { `Add {state.count}`, msg = "add" } },
        { id = "second", title = "Preview", visible = not state.hidden,
          view = function(id) return ui.text(`Rendered {id} {state.count}`) end },
        { id = "never", title = "Costly", view = function() error("inactive tab built") end },
      } },
      { id = "output", size = 140, selected = "second", tabs = {
        { id = "first", title = "Search", view = ui.text "Matches" },
        { id = "second", title = "Log", view = ui.text "Build succeeded" },
      } },
      { id = "notes", visible = state.notes == true, view = function()
        assert(state.notes, "hidden notes built")
        return ui.text "Notes"
      end },
    } }
    return workspace {
      id = "desk", state = state.layout,
      theme = { tabs = "compact", divider = false, frame = { background = "card" } },
      root = { id = "across", row = if state.swapped then { tools, files } else { files, tools } },
    }
  end,
}
"#;

fn open(user: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.to_owned(),
    );
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn window(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "mods/window-1/main.luau", source);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    dir
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(WINDOW, &|_| true, &|_, _| None).unwrap()
}

fn action(ws: &Workspace, label: &str) -> Action {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.name == label && node.local_message)
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(WINDOW, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    assert_eq!(owner, WINDOW);
    action
}

fn click(ws: &mut Workspace, label: &str) {
    ws.dispatch(WINDOW, &action(ws, label));
}

#[test]
fn independent_tab_groups_and_child_actions_survive_reopening() {
    let dir = window(SOURCE);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    assert!(tree(&ws).lines().contains("Build succeeded"));
    click(&mut ws, "Add 0");
    click(&mut ws, "Preview");
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Rendered second 1") && lines.contains("Build succeeded"),
        "{lines}"
    );
    click(&mut ws, "Search");
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Rendered second 1") && lines.contains("Matches"),
        "{lines}"
    );
    click(&mut ws, "Toggle preview");
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Add 1") && !lines.contains("Rendered"),
        "{lines}"
    );
    click(&mut ws, "Toggle preview");
    assert!(tree(&ws).lines().contains("Rendered second 1"));
}

fn split<'a>(ws: &'a Workspace, group: &str) -> &'a Split {
    fn find<'a>(node: &'a Node, group: &str) -> Option<&'a Split> {
        match node {
            Node::Split(split) if split.id.as_ref().is_some_and(|id| id.starts_with(group)) => {
                Some(split)
            },
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|pane| &pane.children)
                .find_map(|child| find(child, group)),
            Node::Stack(stack) => stack.children.iter().find_map(|child| find(child, group)),
            _ => None,
        }
    }
    let view = ws.slot(WINDOW).unwrap().view().unwrap();
    find(view, group).unwrap_or_else(|| panic!("no {group} in {view:?}"))
}

fn resize(ws: &mut Workspace, group: &str, sizes: &[f32]) {
    let Some(Action::Send { to: None, msg }) = &split(ws, group).resize else {
        panic!("no local resize for {group}")
    };
    ws.send(WINDOW, WINDOW, Split::resized(msg, sizes.iter().copied()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn nested_dividers_keep_independent_sizes_by_id_after_reorder_and_restart() {
    let dir = window(SOURCE);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    let across = split(&ws, "desk:across");
    assert_eq!(across.direction, Direction::Row);
    assert!(!across.divider);
    assert_eq!(across.panes[0].size, Some(180.));
    assert_eq!(split(&ws, "desk:tools").direction, Direction::Column);
    resize(&mut ws, "desk:across", &[241., 550.]);
    click(&mut ws, "Toggle notes");
    resize(&mut ws, "desk:tools", &[326., 160., 108.]);
    click(&mut ws, "Toggle notes");
    resize(&mut ws, "desk:tools", &[430., 164., 0.]);
    click(&mut ws, "Preview");
    click(&mut ws, "Swap");
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    let across = &split(&ws, "desk:across").panes;
    assert_eq!(across[0].size, Some(550.));
    assert_eq!(across[1].size, Some(241.));
    assert!(across[1].fixed);
    assert_eq!(across[1].reset, Some(180.));
    assert_eq!((across[1].min, across[1].max), (Some(100.), Some(320.)));
    let down = &split(&ws, "desk:tools").panes;
    assert_eq!((down[0].size, down[1].size), (Some(430.), Some(164.)));
    assert!(!down[2].visible);
    click(&mut ws, "Toggle notes");
    assert_eq!(split(&ws, "desk:tools").panes[2].size, Some(108.));
    assert!(tree(&ws).lines().contains("Rendered second 0"));
}

/// Time dispatch and the resulting Luau view rebuild, outside the harness's
/// search for the tab in the accessibility tree.
#[test]
#[ignore = "timing"]
fn switch_workspace_tabs_cost() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    let preview = action(&ws, "Preview");
    ws.dispatch(WINDOW, &preview);
    let draft = action(&ws, "Draft");
    let mut times = Vec::new();
    for _ in 0..100 {
        for tab in [&draft, &preview] {
            let start = std::time::Instant::now();
            ws.dispatch(WINDOW, tab);
            times.push(start.elapsed());
        }
    }
    assert!(tree(&ws).lines().contains("Rendered second 0"));
    times.sort_unstable();
    eprintln!(
        "Workspace switch median {:?}, p95 {:?}",
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
}

#[test]
fn workspaces_share_state_without_sharing_themes_tabs_or_hidden_views() {
    let dir = window(
        r#"
local workspace = use "app-workspace"
return mod {
  init = function() return { layout = {} } end,
  update = function(state, msg) state.layout[msg.workspace] = msg end,
  view = function(state)
    local function desk(id, theme)
      return workspace {
        id = id, state = state.layout, theme = theme,
        root = { id = "main", tabs = {
          { id = "home", title = "Home" },
          { id = "browse", title = `Browse {id}`, row = {
            { id = "list" },
            { id = "details", visible = false },
          } },
        } },
        render = function(leaf)
          assert(leaf ~= "details", "hidden pane built")
          return ui.text(`{id} shows {leaf}`)
        end,
      }
    end
    return ui.column { desk("top", { frame = { background = "card" }, divider = false }), desk("bottom") }
  end,
}
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    let Some(Node::Stack(column)) = ws.slot(WINDOW).unwrap().view() else {
        panic!("no workspaces")
    };
    let [Node::Stack(top), Node::Stack(bottom)] = &column.children[..] else {
        panic!("expected two workspaces")
    };
    assert_eq!(
        top.look.style.background.unwrap().paint,
        Paint::Token(Token::Card)
    );
    assert!(bottom.look.style.background.is_none());
    click(&mut ws, "Browse top");
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("top shows list") && lines.contains("bottom shows home"),
        "{lines}"
    );
    assert!(!split(&ws, "top:browse").divider);
    click(&mut ws, "Browse bottom");
    assert!(split(&ws, "bottom:browse").divider);
    assert!(tree(&ws).lines().contains("bottom shows list"));
}
