//! Exercise the controls and native terminal nodes of an agent's window.
//! The host starts processes only when it paints those nodes.
use {
    super::*,
    crate::{
        Acting, Input, Instance, Markdown, Split, Terminal, TerminalBackend, TerminalEngine,
        ViewAct, ViewTree,
    },
};

const WINDOW: &str = "window-1#shown";
const SHELLS: &str = r#"
local terminals = use "terminal-workspace"
return mod {
    init = function(previous) return previous or {} end,
    update = function(state) state.other = not state.other end,
    view = function(state)
        return ui.column {
            ui.button { "Switch", msg = "switch" },
            terminals {
                id = "dev", cwd = if state.other then "/other/code" else "/home/code",
                backend = "tmux", engine = "ghostty", draft = "ignored", command = "ignored",
            },
            terminals { id = "test", cwd = "/home/code", backend = "pty" },
        }
    end,
}
"#;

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

fn open(user: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [
            root.join("examples/projects"),
            root.join("examples/plugins/project-editor"),
        ],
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

fn view<'a>(ws: &'a Workspace, owner: &str) -> &'a Node {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(owner).unwrap().view().unwrap()
}

fn instances(ws: &Workspace) -> Vec<Instance> {
    let mut found = Vec::new();
    view(ws, WINDOW).instances(&mut |instance| found.push(instance.clone()));
    found
}

fn owner(ws: &Workspace, id: &str) -> String {
    instances(ws)
        .into_iter()
        .find(|instance| instance.props.get("workspace") == Some(&id.into()))
        .unwrap_or_else(|| panic!("no {id} in {:?}", instances(ws)))
        .key(WINDOW)
}

fn nodes<'a>(ws: &'a Workspace, owner: &str) -> Vec<&'a Node> {
    fn walk<'a>(node: &'a Node, found: &mut Vec<&'a Node>) {
        found.push(node);
        match node {
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, found)),
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|pane| &pane.children)
                .for_each(|child| walk(child, found)),
            _ => {},
        }
    }
    let mut found = Vec::new();
    walk(view(ws, owner), &mut found);
    found
}

fn shells<'a>(ws: &'a Workspace, owner: &str) -> Vec<&'a Terminal> {
    nodes(ws, owner)
        .into_iter()
        .filter_map(|node| match node {
            Node::Terminal(shell) => Some(shell),
            _ => None,
        })
        .collect()
}

fn ids(ws: &Workspace, owner: &str) -> Vec<String> {
    shells(ws, owner)
        .iter()
        .map(|shell| shell.id.clone())
        .collect()
}

fn tree(ws: &Workspace, owner: &str) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(owner, &|_| true, &|_, _| None).unwrap()
}

fn action(ws: &Workspace, owner: &str, label: &str, index: usize) -> Action {
    let tree = tree(ws, owner);
    let node = tree
        .nodes
        .iter()
        .filter(|n| n.local_message && n.name == label)
        .nth(index)
        .unwrap_or_else(|| panic!("missing {label} {index} in {}", tree.lines()));
    let Ok(Acting::Send {
        owner: target,
        action,
    }) = ws.view_act(owner, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} doesn't click")
    };
    assert_eq!(target, owner);
    action
}

fn click(ws: &mut Workspace, owner: &str, label: &str) {
    ws.dispatch(owner, &action(ws, owner, label, 0));
}

fn rename(ws: &mut Workspace, owner: &str, value: &str) {
    click(ws, owner, "Rename tab");
    let tree = tree(ws, owner);
    let field = tree.nodes.iter().find(|n| n.role == "textbox").unwrap();
    let Ok(Acting::Fill {
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        owner,
        &|_| true,
        &field.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("rename field takes no text")
    };
    ws.send(owner, owner, Input::message(&msg, &text));
    click(ws, owner, "Save");
}

#[test]
fn sessions_are_scoped_by_folder_and_workspace_and_return_on_restart() {
    let dir = window(SHELLS);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    let dev = owner(&ws, "dev");
    let test = owner(&ws, "test");
    let first = ids(&ws, &dev);
    let other = ids(&ws, &test);
    assert_ne!(first, other);
    let shell = shells(&ws, &dev)[0];
    assert_eq!(shell.cwd.as_deref(), Some("/home/code"));
    assert_eq!(shell.backend, TerminalBackend::Tmux);
    assert_eq!(shell.engine, TerminalEngine::Ghostty);
    assert!(shell.draft.is_none() && shell.shell.is_none());
    assert_eq!(shells(&ws, &test)[0].backend, TerminalBackend::Pty);
    rename(&mut ws, &dev, "Compile");
    click(&mut ws, &dev, "New terminal");
    let second = ids(&ws, &dev);
    assert_ne!(first, second);
    click(&mut ws, &dev, "Compile");
    assert_eq!(ids(&ws, &dev), first);
    click(&mut ws, WINDOW, "Switch");
    let switched = owner(&ws, "dev");
    assert_ne!(switched, dev);
    assert_eq!(
        shells(&ws, &switched)[0].cwd.as_deref(),
        Some("/other/code")
    );
    assert_ne!(ids(&ws, &switched), first);
    assert!(!tree(&ws, &switched).lines().contains("Compile"));
    click(&mut ws, WINDOW, "Switch");
    assert_eq!(owner(&ws, "dev"), dev);
    assert_eq!(ids(&ws, &dev), first);
    click(&mut ws, &dev, "Shell 2");
    assert_eq!(ids(&ws, &dev), second);
    assert_eq!(ids(&ws, &test), other);
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    assert_eq!(ids(&ws, &dev), second);
    click(&mut ws, &dev, "Compile");
    assert_eq!(ids(&ws, &dev), first);
}

fn splits<'a>(ws: &'a Workspace, owner: &str) -> Vec<&'a Split> {
    nodes(ws, owner)
        .into_iter()
        .filter_map(|node| match node {
            Node::Split(split) => Some(split),
            _ => None,
        })
        .collect()
}

fn resize(ws: &mut Workspace, owner: &str, index: usize, sizes: impl IntoIterator<Item = f32>) {
    let Some(Action::Send { to: None, msg }) = &splits(ws, owner)[index].resize else {
        panic!("missing split resize handler")
    };
    ws.send(owner, owner, Split::resized(msg, sizes));
}

fn focused(ws: &Workspace, owner: &str) -> Vec<String> {
    nodes(ws, owner)
        .iter()
        .filter_map(|n| match n {
            Node::Stack(stack)
                if stack
                    .look
                    .class
                    .iter()
                    .any(|class| class == "pane-frame-focused") =>
            {
                match &stack.children.last().unwrap() {
                    Node::Stack(body) => match &body.children[0] {
                        Node::Terminal(terminal) => Some(terminal.id.clone()),
                        _ => None,
                    },
                    _ => None,
                }
            },
            _ => None,
        })
        .collect()
}

fn exit(ws: &mut Workspace, owner: &str, template: &Data) {
    ws.send(
        owner,
        owner,
        Markdown::note(template, [("exited", true.into())]),
    );
}

#[test]
fn nested_splits_focus_resize_and_collapse_only_the_exiting_pane() {
    let dir = window(SHELLS);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    let dev = owner(&ws, "dev");
    let original = ids(&ws, &dev);
    click(&mut ws, &dev, "Split right");
    let pair = ids(&ws, &dev);
    assert_eq!(pair[0], original[0]);
    assert_ne!(pair[1], pair[0]);
    assert_eq!(focused(&ws, &dev), pair[1..]);
    let down = action(&ws, &dev, "Split down", 1);
    ws.dispatch(&dev, &down);
    let three = ids(&ws, &dev);
    assert_eq!(three[..2], pair);
    assert_eq!(focused(&ws, &dev), three[2..]);
    click(&mut ws, &dev, "Pane 1");
    assert_eq!(focused(&ws, &dev), original);
    resize(&mut ws, &dev, 0, [310., 650.]);
    resize(&mut ws, &dev, 1, [240., 360.]);
    click(&mut ws, &dev, "New terminal");
    assert!(splits(&ws, &dev).is_empty());
    click(&mut ws, &dev, "Split down");
    let independent = ids(&ws, &dev);
    click(&mut ws, &dev, "Shell 1");
    ws.flush();
    drop(ws);

    let mut ws = open(dir.path(), &memory);
    let groups = splits(&ws, &dev);
    assert_eq!(groups[0].direction, Direction::Row);
    assert_eq!(groups[1].direction, Direction::Column);
    assert_eq!(groups[0].panes[0].size, Some(310.));
    assert_eq!(groups[1].panes[1].size, Some(360.));
    assert_eq!(ids(&ws, &dev), three);
    assert_eq!(focused(&ws, &dev), original);
    let ended = shells(&ws, &dev)[1].exit.clone().unwrap();
    exit(&mut ws, &dev, &ended);
    assert_eq!(ids(&ws, &dev), [three[0].clone(), three[2].clone()]);
    assert_eq!(splits(&ws, &dev)[0].panes[0].size, Some(310.));
    click(&mut ws, &dev, "Shell 4");
    exit(&mut ws, &dev, &ended);
    assert_eq!(ids(&ws, &dev), independent);
}

#[test]
fn closing_requires_confirmation_and_reopens_the_same_shell_until_exit() {
    let dir = window(SHELLS);
    let mut ws = open(dir.path(), &Memory::default());
    let dev = owner(&ws, "dev");
    click(&mut ws, &dev, "Split right");
    let pair = ids(&ws, &dev);
    // The first Close belongs to the strip, the next to the first pane.
    let close_pane = action(&ws, &dev, "Close", 1);
    ws.dispatch(&dev, &close_pane);
    let stale = action(&ws, &dev, "Close pane", 0);
    click(&mut ws, &dev, "Cancel");
    ws.dispatch(&dev, &stale);
    assert_eq!(ids(&ws, &dev), pair);
    click(&mut ws, &dev, "Close");
    assert!(tree(&ws, &dev).lines().contains("Shells keep running"));
    assert_eq!(ids(&ws, &dev), pair);
    click(&mut ws, &dev, "Close tab");
    assert!(ids(&ws, &dev).is_empty());
    click(&mut ws, &dev, "Reopen");
    assert_eq!(ids(&ws, &dev), pair);
    ws.dispatch(&dev, &close_pane);
    click(&mut ws, &dev, "Close pane");
    assert_eq!(ids(&ws, &dev), pair[1..]);
    click(&mut ws, &dev, "Reopen");
    assert_eq!(ids(&ws, &dev), pair[..1]);
    let ended = shells(&ws, &dev)[0].exit.clone().unwrap();
    click(&mut ws, &dev, "Close");
    click(&mut ws, &dev, "Close tab");
    exit(&mut ws, &dev, &ended);
    assert!(!tree(&ws, &dev).lines().contains("Reopen"));
    let last = shells(&ws, &dev)[0].exit.clone().unwrap();
    exit(&mut ws, &dev, &last);
    assert!(ids(&ws, &dev).is_empty(), "last exit must not respawn");
    click(&mut ws, &dev, "New terminal");
    assert!(!pair.contains(&ids(&ws, &dev)[0]));
}

#[test]
fn detached_shells_still_take_a_slot_and_exits_free_it() {
    let dir = window(SHELLS);
    let mut ws = open(dir.path(), &Memory::default());
    let dev = owner(&ws, "dev");
    let first = shells(&ws, &dev)[0].exit.clone().unwrap();
    let split = action(&ws, &dev, "Split right", 0);
    // Repeatedly split the original leaf, the deepest legal tree for
    // the host's eight-shell limit.
    for _ in 1..8 {
        ws.dispatch(&dev, &split);
    }
    let all = ids(&ws, &dev);
    assert_eq!(all.len(), 8);
    assert!(tree(&ws, &dev).lines().contains("Eight shells open"));
    ws.dispatch(&dev, &split);
    assert_eq!(ids(&ws, &dev), all);
    click(&mut ws, &dev, "Close");
    click(&mut ws, &dev, "Close tab");
    assert!(tree(&ws, &dev).lines().contains("Eight shells open"));
    exit(&mut ws, &dev, &first);
    click(&mut ws, &dev, "New terminal");
    assert!(!all.contains(&ids(&ws, &dev)[0]));
    click(&mut ws, &dev, "Reopen");
    assert_eq!(ids(&ws, &dev), all[1..]);
}

#[test]
fn workbench_switches_editor_shells_and_changes_together() {
    let dir = window(
        r#"
local project = use "project-workspace"
return mod {
    init = function() return { layout = {} } end,
    update = function(state, msg)
        if msg == "swap" then state.other = not state.other
        else state.layout[msg.workspace] = msg end
    end,
    view = function(state)
        local path = if state.other then "/two/app" else "/one/app"
        return project {
            id = "bench", path = path, state = state.layout, backend = "herdr-core",
            changes = ui.button { `Changes {path}`, msg = "swap" },
        }
    end,
}
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    let editor = |ws: &Workspace| {
        instances(ws)
            .into_iter()
            .find(|i| i.key(WINDOW).starts_with("project-editor#"))
            .unwrap()
    };
    let first = editor(&ws);
    let bench = owner(&ws, "bench");
    assert_eq!(shells(&ws, &bench)[0].backend, TerminalBackend::HerdrCore);
    click(&mut ws, &bench, "Split down");
    let pair = ids(&ws, &bench);
    resize(&mut ws, WINDOW, 0, [410., 490., 325.]);
    assert_eq!(splits(&ws, WINDOW)[0].panes[2].size, Some(325.));
    click(&mut ws, WINDOW, "Changes /one/app");
    let second = editor(&ws);
    assert_ne!(first.id, second.id);
    assert_eq!(second.props.get("path"), Some(&"/two/app".into()));
    let other = owner(&ws, "bench");
    assert_ne!(bench, other);
    assert_eq!(shells(&ws, &other)[0].cwd.as_deref(), Some("/two/app"));
    click(&mut ws, WINDOW, "Changes /two/app");
    assert_eq!(editor(&ws), first);
    assert_eq!(ids(&ws, &bench), pair);
}

#[test]
fn project_window_disables_its_shell_and_builds_the_injected_view_only_when_shown() {
    let dir = window(
        r#"
local project = use "project-workspace"
return mod {
    init = function(previous) return previous or { layout = {} } end,
    update = function(state, msg)
        if type(msg) == "table" and msg.workspace then
            state.layout[msg.workspace] = msg
        elseif msg == "review" then
            state.reviewed = true
        end
    end,
    view = function(state)
        return project {
            id = "dev", path = "/home/code", file = "main.rs", layout = "sessions", state = state.layout,
            changes = function(path)
                return ui.button { if state.reviewed then "Reviewed" else `Review {path}`, msg = "review" }
            end,
        }
    end,
}
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    let dev = owner(&ws, "dev");
    let editor = instances(&ws)
        .into_iter()
        .find(|i| i.key(WINDOW).starts_with("project-editor#"))
        .unwrap();
    assert_eq!(editor.props.get("terminal"), Some(&false.into()));
    assert_eq!(editor.props.get("file"), Some(&"main.rs".into()));
    assert_eq!(shells(&ws, &dev)[0].cwd.as_deref(), Some("/home/code"));
    assert_eq!(shells(&ws, &dev)[0].backend, TerminalBackend::Auto);
    assert_eq!(shells(&ws, &dev)[0].engine, TerminalEngine::Alacritty);
    click(&mut ws, &dev, "Split right");
    let pair = ids(&ws, &dev);
    assert!(!tree(&ws, WINDOW).lines().contains("Review /home/code"));
    click(&mut ws, WINDOW, "Changes");
    click(&mut ws, WINDOW, "Review /home/code");
    assert!(tree(&ws, WINDOW).lines().contains("Reviewed"));
    click(&mut ws, WINDOW, "Files");
    assert!(instances(&ws).contains(&editor));
    assert_eq!(ids(&ws, &dev), pair);
}

#[test]
#[ignore = "timing"]
fn switch_tabs_with_nested_terminals() {
    let dir = window(SHELLS);
    let mut ws = open(dir.path(), &Memory::default());
    let dev = owner(&ws, "dev");
    click(&mut ws, &dev, "Split right");
    click(&mut ws, &dev, "Split down");
    click(&mut ws, &dev, "New terminal");
    let first = action(&ws, &dev, "Shell 1", 0);
    ws.dispatch(&dev, &first);
    let second = action(&ws, &dev, "Shell 4", 0);
    let expected = ids(&ws, &dev);
    let mut times = Vec::new();
    for _ in 0..100 {
        for tab in [&second, &first] {
            let start = std::time::Instant::now();
            ws.dispatch(&dev, tab);
            times.push(start.elapsed());
        }
    }
    assert_eq!(ids(&ws, &dev), expected);
    times.sort_unstable();
    eprintln!(
        "Terminal tab switch median {:?}, p95 {:?}",
        times[times.len() / 2],
        times[times.len() * 95 / 100]
    );
}
