//! Synthetic, isolated Code View draws through the production list reader.
#![allow(clippy::unwrap_used)]

use {
    moonframe_core::{Action, Data, ListWindow, Node, SHELL, Stack, Workspace},
    std::{fs, time::Instant},
    tempfile::TempDir,
};

const COMPONENT: &str = include_str!("../../../app/components/code-view.luau");

fn open(component: &str, source: &str) -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(root.join("components/code-view.luau"), component).unwrap();
    fs::write(root.join("main.luau"), source).unwrap();
    let ws = Workspace::open(root, false);
    healthy(&ws);
    (dir, ws)
}

fn healthy(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

// Exercise the callback from a component row, with the same lack of a
// mod call site as when the host invokes Code View directly.
fn probe(body: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(root.join("components/code-view.luau"), COMPONENT).unwrap();
    fs::write(
        root.join("components/probe.luau"),
        format!(
            r#"
        local code = use "code-view"
        return component {{ build = function(props)
            if not props or not props.run then return ui.text "preview" end
            return ui.list {{ count = 1, row_height = 20, row = function()
                {body}
                return ui.text "ok"
            end }}
        end }}
    "#
        ),
    )
    .unwrap();
    fs::write(
        root.join("main.luau"),
        r#"
        local probe = use "probe"
        return mod {view = function() return probe {run = true} end}
    "#,
    )
    .unwrap();
    let ws = Workspace::open(root, false);
    healthy(&ws);
    assert!(
        matches!(&ws.list(SHELL, "list").unwrap().rows[0], Node::Text(text) if text.text == "ok")
    );
}

#[test]
fn snapshots_only_promote_private_trees_and_expire_by_list_and_window() {
    probe(
        r#"
        local lines = table.create(501, "hello")
        local p = { id = "a", lines = lines, grow = true, event = "open", to = "sink" }
        local function first()
            return code(p)[2].row(1)
        end
        local exposed = first()
        exposed.msg.open = 42
        local row = first()
        assert(row ~= exposed and row.msg.open == 1 and first() == row)
        assert(table.isfrozen(row) and table.isfrozen(row.msg) and table.isfrozen(row.class))
        assert(table.isfrozen(row[1][1]) and table.isfrozen(row[2]))
        assert(not table.isfrozen(lines) and not table.isfrozen(p))
        p.id = "b"
        first()
        local other = first()
        assert(other ~= row and other == first())
        p.id = "a"
        assert(first() == row)
        code { id = "a", lines = {}, grow = true }
        assert(first() ~= row)
        p.id = "b"
        assert(first() == other)
        local list = code(p)[2]
        for i = 2, 130 do
            local fresh = list.row(i)
            assert(not table.isfrozen(fresh))
        end
        assert(first() ~= other)
    "#,
    );
}

#[test]
fn rereads_inputs_and_never_freezes_or_replays_caller_values() {
    probe(
        r#"
        local lines = table.create(501, "hello")
        local p = {lines = lines, grow = true}
        local function first()
            return code(p)[2].row(1)
        end
        local function change(t, k, v)
            local before = t[k]
            first()
            local prior = first()
            assert(first() == prior)
            t[k] = v
            local fresh = first()
            assert(fresh ~= prior and not table.isfrozen(fresh), k)
            local current = first()
            assert(current == first(), k)
            t[k] = before
            assert(first() ~= current, k)
        end
        change(lines, 1, "edited")
        change(p, "start", 42)
        change(p, "highlight", {1})
        change(p, "numbers", false)
        change(p, "language", "go")
        change(p, "event", "click")
        change(p, "to", "other")
        local small = first()
        local wide = code {lines=table.create(1000, "hello"), grow=true}[2].row(1)
        assert(wide[1].width > small[1].width)

        local cycle = {}
        cycle.loop = cycle
        for _, value in { cycle, function() end, string.rep("x", 4097) } do
            p.to = value
            first()
            local a, b = first(), first()
            assert(a ~= b and not table.isfrozen(b) and b.to == value)
        end
        cycle.changed = true
        p.to = nil
        local reads = 0
        lines[1] = nil
        setmetatable(lines, { __index = function(_, i)
            assert(i == 1)
            reads += 1
            return if reads < 4 then "same" else cycle
        end })
        local draw = code(p)[2].row
        draw(1)
        assert(draw(1) == draw(1))
        assert(draw(1)[2].text == cycle and reads == 4 and not table.isfrozen(cycle))
    "#,
    );
}

#[test]
fn inline_lines_and_mod_call_sites_stay_fresh() {
    let (_dir, mut ws) = open(
        COMPONENT,
        r#"
        local code = use "code-view"
        local lines = table.create(501, "long")
        local function check(draw)
            draw(1)
            local a = draw(1)
            local b = draw(1)
            assert(not table.isfrozen(a) and not table.isfrozen(b), "direct rows must be mutable")
            assert(a.__line and b.__line and a.__line ~= b.__line)
            assert(a[2].__line == a.__line and b[2].__line == b.__line)
            a[2].text = "edited"
            a.msg.jump = 99
            assert(b[2].text == "long" and b.msg.jump == 1)
        end
        local saved
        return mod { view = function(_, app)
            local tick = app.tick or 0
            local view = code {lines = lines, grow = true, event = "jump"}
            if tick == 0 then
                local inline = code {lines = {"short"}, grow = true}
                assert(inline[2].type == "column" and not table.isfrozen(inline[2][1]))
                check(code {id = "cold", lines = lines, grow = true, event = "jump"}[2].row)
            elseif tick == 3 then
                check(saved)
                check(view[2].row)
            end
            saved = view[2].row
            return view
        end }
    "#,
    );
    // Host draws record, seal, then hit before the mod calls either callback.
    ws.set_host("tick", 1_i64.into());
    healthy(&ws);
    let original = stack(&ws, 0).clone();
    let address = stack(&ws, 0).children.as_ptr();
    for tick in [2_i64, 3] {
        let views = ws.views_run();
        ws.set_host("tick", tick.into());
        healthy(&ws);
        assert!(ws.views_run() > views);
        assert_eq!(stack(&ws, 0).children.as_ptr(), address);
        assert_eq!(stack(&ws, 0), &original);
    }
}

const VIEW: &str = r#"
local code = use "code-view"
local stable = table.create(600, "local x = 1")
return mod { view = function(_, app)
    local tick = app.tick or 0
    local mode = app.mode
    local lines = stable
    if mode == "churn" or mode == "partial" then
        lines = table.clone(stable)
        for i = 1, 64, if mode == "partial" then 4 else 1 do
            lines[i] = tostring(tick + i)
        end
    end
    return code { lines = lines, grow = true,
        event = if mode == "action" then "jump" else "open",
        to = if mode == "action" then "other" else "sink",
        start = if mode == "action" then 10 else 1 }
end }
"#;

fn rows(ws: &Workspace) -> &[Node] {
    &ws.list(SHELL, "code-view").unwrap().rows
}

fn stack(ws: &Workspace, i: usize) -> &Stack {
    let Node::Stack(row) = &rows(ws)[i] else {
        panic!("expected line")
    };
    row
}

#[test]
fn checked_nodes_transfer_only_for_unchanged_lines_and_scroll_uses_current_actions() {
    let (_dir, mut ws) = open(COMPONENT, VIEW);
    ws.set_host("mode", "partial".into());
    ws.set_host("tick", 1_i64.into());
    let address = |ws: &Workspace, i| stack(ws, i).children.as_ptr();
    let before: Vec<_> = (0..rows(&ws).len()).map(|i| address(&ws, i)).collect();
    let views = ws.views_run();
    ws.set_host("tick", 2_i64.into());
    healthy(&ws);
    assert!(ws.views_run() > views);
    for (i, old) in before.into_iter().enumerate() {
        assert_eq!(address(&ws, i) == old, i % 4 != 0, "offset {i}");
    }
    ws.set_host("mode", "action".into());
    for start in [0, 520] {
        if start != 0 {
            assert!(ws.set_list_window(SHELL, "code-view", ListWindow { start, len: 8 }));
        }
        healthy(&ws);
        assert_eq!(
            stack(&ws, 0).action,
            Some(Action::Send {
                to: Some("other".into()),
                msg: Data::map([("jump", Data::from(i64::try_from(start + 10).unwrap()))]),
            })
        );
    }
}

#[test]
fn same_list_and_message_stay_with_the_drawing_owner() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(root.join("components/code-view.luau"), COMPONENT).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"
        return mod {view = function() return ui.row {ui.mount "left", ui.mount "right"} end}
    "#,
    )
    .unwrap();
    for owner in ["left", "right"] {
        let path = root.join("mods").join(owner);
        fs::create_dir_all(&path).unwrap();
        fs::write(
            path.join("main.luau"),
            r#"
            local code = use "code-view"
            return mod {
                init = function() return { clicked = 0 } end,
                update = function(state, msg) state.clicked = msg.jump end,
                view = function(_, app)
                    local tick = app.tick
                    return code { lines = table.create(501, "same"), grow = true, event = "jump" }
                end,
            }
        "#,
        )
        .unwrap();
    }
    let mut ws = Workspace::open(root, false);
    for tick in 1_i64..=2 {
        ws.set_host("tick", tick.into());
        healthy(&ws);
    }
    let Node::Stack(row) = &ws.list("right", "code-view").unwrap().rows[2] else {
        panic!("expected line")
    };
    let action = row.action.clone().unwrap();
    ws.dispatch("right", &action);
    healthy(&ws);
    for (owner, expected) in [("left", 0), ("right", 3)] {
        assert_eq!(
            ws.slot(owner).unwrap().state_field("clicked"),
            Some(Data::Integer(expected))
        );
    }
}

#[test]
#[ignore = "paired synthetic workspace replay, see plans/perf-reuse.md"]
fn paired_replay() {
    let fresh = match std::env::var_os("CODE_VIEW_BASELINE") {
        Some(path) => fs::read_to_string(path).unwrap(),
        None => COMPONENT.replace(
            "local listed_line, release_lines = pure_rows(line)",
            "local function listed_line(_, _, ...) return line(...) end\nlocal function release_lines() end",
        ),
    };
    assert_ne!(fresh, COMPONENT);
    for mode in ["stable", "partial", "churn"] {
        let mut pair = [open(&fresh, VIEW), open(COMPONENT, VIEW)];
        for (_, ws) in &mut pair {
            ws.set_host("mode", mode.into());
        }
        let mut times = [Vec::new(), Vec::new()];
        for tick in 0_i64..110 {
            for i in if tick % 2 == 0 {
                [0, 1]
            } else {
                [1, 0]
            } {
                let ws = &mut pair[i].1;
                let before = ws.views_run();
                let start = Instant::now();
                ws.set_host("tick", tick.into());
                let ns = start.elapsed().as_nanos();
                assert!(ws.views_run() > before);
                healthy(ws);
                if tick >= 10 {
                    times[i].push(ns);
                }
            }
            let [(_, baseline), (_, current)] = &pair;
            assert_eq!(rows(current).len(), ListWindow::FIRST.len);
            assert_eq!(rows(baseline), rows(current));
        }
        for (name, mut samples) in ["fresh", "reuse"].into_iter().zip(times) {
            samples.sort_unstable();
            println!("{mode} {name} ns p50={} p95={}", samples[49], samples[94]);
        }
    }
}
