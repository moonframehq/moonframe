//! Splitting, Cmd-moving, and cross-tab pane rearrangement in the starter app
//! (`app/main.luau`, `app/components/tabbed.luau`, `app/mods/editor/main.luau`).

use {super::*, std::collections::BTreeMap};

fn map(entries: &[(&str, Data)]) -> Data {
    Data::Map(
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn tabs_state(memory: &Memory) -> BTreeMap<String, Data> {
    let Some(Data::Map(state)) = memory.0.borrow().0.get("mod:shell/tabbed#main").cloned() else {
        panic!("missing persisted state for shell/tabbed#main");
    };
    state
}

fn tab_ids(memory: &Memory) -> Vec<String> {
    let Some(Data::List(tabs)) = tabs_state(memory).get("tabs").cloned() else {
        panic!("missing tabs list");
    };
    tabs.into_iter()
        .map(|tab| match tab {
            Data::Map(fields) => match fields.get("id") {
                Some(Data::String(id)) => id.clone(),
                other => panic!("unexpected tab id: {other:?}"),
            },
            other => panic!("unexpected tab entry: {other:?}"),
        })
        .collect()
}

fn selected_tab(memory: &Memory) -> BTreeMap<String, Data> {
    let Some(Data::Map(editor)) = memory.0.borrow().0.get("mod:editor").cloned() else {
        panic!("missing persisted state for mod:editor");
    };
    let Some(Data::Map(tab)) = editor.get("tab").cloned() else {
        panic!("missing selected tab in mod:editor: {editor:?}");
    };
    tab
}

#[test]
fn starter_app_splits_rearranges_and_collapses_panes_with_selective_cmd_redraw() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    // With only 1 tab and 1 pane, there is nowhere to move it, so holding Cmd
    // does not flash the move hint in the editor.
    assert!(workspace.set_modifiers(crate::Held {
        cmd: true,
        secondary: true,
        ..crate::Held::default()
    }));
    let single_view = format!("{:?}", workspace.slot("editor").unwrap().view().unwrap());
    assert!(
        !single_view.contains("Drag any pane to move"),
        "{single_view}"
    );
    assert!(workspace.set_modifiers(crate::Held::default()));

    // Toolbar split creates a 2-pane row split inside the active tab.
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("row"))]));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let tab = selected_tab(&memory);
    let Some(Data::Map(split_root)) = tab.get("root") else {
        panic!("expected split root after toolbar split: {tab:?}");
    };
    assert_eq!(split_root.get("kind"), Some(&Data::from("row")));
    let Some(Data::Map(panes)) = tab.get("panes") else {
        panic!("expected panes map: {tab:?}");
    };
    assert_eq!(panes.len(), 2);

    // Holding Cmd once panes can move redraws only views that read
    // `app.modifiers` (never the shell, tab strip, sidebars, or status widgets)
    // and shows the bottom move hint. The gallery's previews, which grow with
    // each component that reads a key, are not the app's.
    workspace.show_demos(false);
    let views_before = workspace.views_run();
    assert!(workspace.set_modifiers(crate::Held {
        cmd: true,
        secondary: true,
        ..crate::Held::default()
    }));
    let delta = workspace.views_run() - views_before;
    assert!(
        delta <= 2,
        "only views reading app.modifiers should redraw on Cmd (got {delta})"
    );
    let editor_view = format!("{:?}", workspace.slot("editor").unwrap().view().unwrap());
    assert!(
        editor_view.contains("Drag any pane to move"),
        "{editor_view}"
    );

    // Re-split main-1 onto the top edge of main-2 via editor's pane_drop.
    let drop_top = map(&[
        ("action", Data::from("pane_drop")),
        ("phase", Data::from("drop")),
        ("target", Data::from("main-2")),
        ("x", Data::Number(0.5)),
        ("y", Data::Number(0.1)),
        (
            "carry",
            map(&[
                ("pane", Data::from("main-1")),
                ("scope", Data::from("tabs:main")),
            ]),
        ),
    ]);
    workspace.send("editor", "editor", drop_top);
    let tab = selected_tab(&memory);
    let Some(Data::Map(split_root)) = tab.get("root") else {
        panic!("expected split root after re-split: {tab:?}");
    };
    assert_eq!(split_root.get("kind"), Some(&Data::from("column")));
    assert_eq!(
        split_root.get("a").and_then(|n| match n {
            Data::Map(m) => m.get("id"),
            _ => None,
        }),
        Some(&Data::from("main-1"))
    );

    // Center drop swaps main-1 and main-2 in place.
    let swap = map(&[
        ("action", Data::from("pane_drop")),
        ("phase", Data::from("drop")),
        ("target", Data::from("main-2")),
        ("x", Data::Number(0.5)),
        ("y", Data::Number(0.5)),
        (
            "carry",
            map(&[
                ("pane", Data::from("main-1")),
                ("scope", Data::from("tabs:main")),
            ]),
        ),
    ]);
    workspace.send("editor", "editor", swap);
    let tab = selected_tab(&memory);
    let Some(Data::Map(split_root)) = tab.get("root") else {
        panic!("expected split root after swap: {tab:?}");
    };
    assert_eq!(
        split_root.get("a").and_then(|n| match n {
            Data::Map(m) => m.get("id"),
            _ => None,
        }),
        Some(&Data::from("main-2"))
    );

    // When one split pane's shell exits, only that pane closes and the tab
    // collapses back into a plain single-pane tab keeping the survivor's id.
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("tab_report", Data::from("main-2")),
            ("exited", Data::Bool(true)),
        ]),
    );
    let tab = selected_tab(&memory);
    assert!(
        !tab.contains_key("root"),
        "collapsed to single pane: {tab:?}"
    );
    assert_eq!(tab.get("id"), Some(&Data::from("main-1")));
    assert_eq!(tab_ids(&memory), ["main-1"]);
}

#[test]
fn starter_app_moves_panes_across_tabs_merges_tabs_and_rejects_foreign_drops() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    let bar = "shell/tabbed#main";

    // Open a second tab (browser).
    workspace.send(bar, bar, map(&[("pick", Data::from("component:browser"))]));
    assert_eq!(tab_ids(&memory), ["main-1", "main-2"]);

    // Foreign-window and wrong-scope drops are rejected on both strip and editor.
    for (scope, other_window) in [("tabs:main", true), ("tabs:bottom", false)] {
        let mut bad_tab_drop = BTreeMap::from([
            ("action".to_owned(), Data::from("tab_drop")),
            ("phase".to_owned(), Data::from("drop")),
            ("dest".to_owned(), Data::from("main-1")),
            ("x".to_owned(), Data::Number(0.1)),
            (
                "carry".to_owned(),
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from("main-2")),
                    ("scope", Data::from(scope)),
                ]),
            ),
        ]);
        if other_window {
            bad_tab_drop.insert("other_window".to_owned(), Data::Bool(true));
        }
        workspace.send(bar, bar, Data::Map(bad_tab_drop));
        assert_eq!(tab_ids(&memory), ["main-1", "main-2"]);

        let mut bad_pane_drop = BTreeMap::from([
            ("action".to_owned(), Data::from("pane_drop")),
            ("phase".to_owned(), Data::from("drop")),
            ("target".to_owned(), Data::from("main-2")),
            ("x".to_owned(), Data::Number(0.9)),
            ("y".to_owned(), Data::Number(0.5)),
            (
                "carry".to_owned(),
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from("main-1")),
                    ("scope", Data::from(scope)),
                ]),
            ),
        ]);
        if other_window {
            bad_pane_drop.insert("other_window".to_owned(), Data::Bool(true));
        }
        workspace.send("editor", "editor", Data::Map(bad_pane_drop));
        assert_eq!(tab_ids(&memory), ["main-1", "main-2"]);
    }

    // Reorder tabs by dropping main-2 before main-1.
    workspace.send(
        bar,
        bar,
        map(&[
            ("action", Data::from("tab_drop")),
            ("phase", Data::from("drop")),
            ("dest", Data::from("main-1")),
            ("x", Data::Number(0.1)),
            (
                "carry",
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from("main-2")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    assert_eq!(tab_ids(&memory), ["main-2", "main-1"]);

    // Drag tab main-1 onto the right edge of selected pane main-2 to merge into a split.
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("drop")),
            ("target", Data::from("main-2")),
            ("x", Data::Number(0.9)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from("main-1")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    assert_eq!(tab_ids(&memory), ["main-2"]);
    let tab = selected_tab(&memory);
    assert!(tab.contains_key("root"), "merged into split tree: {tab:?}");

    // Drop pane main-1 onto `+` (dest omitted) to tear it off into its own tab.
    workspace.send(
        bar,
        bar,
        map(&[
            ("action", Data::from("tab_drop")),
            ("phase", Data::from("drop")),
            (
                "carry",
                map(&[
                    ("pane", Data::from("main-1")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    assert_eq!(tab_ids(&memory), ["main-2", "main-1"]);

    // Drop pane main-1 onto tab main-2 to merge it back into main-2.
    workspace.send(
        bar,
        bar,
        map(&[
            ("action", Data::from("tab_drop")),
            ("phase", Data::from("drop")),
            ("dest", Data::from("main-2")),
            (
                "carry",
                map(&[
                    ("pane", Data::from("main-1")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    assert_eq!(tab_ids(&memory), ["main-2"]);
    let tab = selected_tab(&memory);
    assert!(tab.contains_key("root"), "moved back into main-2: {tab:?}");
}

#[test]
fn drop_cues_only_appear_when_dropping_would_change_the_layout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    let bar = "shell/tabbed#main";

    // Start with a 2-pane horizontal split: row(main-1, main-2).
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("row"))]));

    let hover_pane_view =
        |workspace: &mut Workspace, source: &str, target: &str, x: f64, y: f64| {
            workspace.send(
                "editor",
                "editor",
                map(&[
                    ("action", Data::from("pane_drop")),
                    ("phase", Data::from("over")),
                    ("target", Data::from(target)),
                    ("x", Data::Number(x)),
                    ("y", Data::Number(y)),
                    (
                        "carry",
                        map(&[
                            ("pane", Data::from(source)),
                            ("scope", Data::from("tabs:main")),
                        ]),
                    ),
                ]),
            );
            format!("{:?}", workspace.slot("editor").unwrap().view().unwrap())
        };

    // Hovering a pane over itself shows no drop cue.
    assert!(
        !hover_pane_view(&mut workspace, "main-2", "main-2", 0.5, 0.5).contains("split-tree-drop"),
        "dropping a pane on itself shows no cue"
    );

    // Crossing immediately into the neighboring pane's near edge (x=0.95)
    // falls back to full-pane swap (width=1.0, height=1.0 on target leaf) with
    // zero dead zone — and its far edge (x=0.05) also normalizes to full-pane
    // swap instead of showing an impossible 25% strip!
    for x in [0.95, 0.5, 0.05] {
        let view = hover_pane_view(&mut workspace, "main-2", "main-1", x, 0.5);
        assert!(view.contains("split-tree-drop"), "x={x}: {view}");
        assert!(
            view.contains(
                "Area { left: Some(0.0), top: Some(0.0), width: Some(1.0), height: Some(1.0) }"
            ),
            "2-pane horizontal swap cue should fill the target pane (x={x}): {view}"
        );
    }

    // Hovering the top/bottom edge in a 2-pane horizontal split previews the
    // exact full-width half the pane will occupy after dropping (not a 25% quarter).
    let top_view = hover_pane_view(&mut workspace, "main-2", "main-1", 0.5, 0.1);
    assert!(
        top_view.contains(
            "Area { left: Some(0.0), top: Some(0.0), width: Some(1.0), height: Some(0.5) }"
        ),
        "top split cue should span full width: {top_view}"
    );
    let bottom_view = hover_pane_view(&mut workspace, "main-2", "main-1", 0.5, 0.9);
    assert!(
        bottom_view.contains(
            "Area { left: Some(0.0), top: Some(0.5), width: Some(1.0), height: Some(0.5) }"
        ),
        "bottom split cue should span full width: {bottom_view}"
    );

    // Dropping right pane on left pane's near edge executes the swap it previewed.
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("drop")),
            ("target", Data::from("main-1")),
            ("x", Data::Number(0.95)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("pane", Data::from("main-2")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    let tab = selected_tab(&memory);
    let Some(Data::Map(split_root)) = tab.get("root") else {
        panic!("expected split root after swap: {tab:?}");
    };
    assert_eq!(
        split_root.get("a").and_then(|n| match n {
            Data::Map(m) => m.get("id"),
            _ => None,
        }),
        Some(&Data::from("main-2"))
    );

    // Open a second tab and verify no-op tab reorder hovers show no `.tabs-drop` highlight.
    workspace.send(bar, bar, map(&[("pick", Data::from("component:browser"))]));
    let tabs = tab_ids(&memory);
    assert_eq!(tabs.len(), 2);
    let (tab1, tab2) = (tabs[0].as_str(), tabs[1].as_str());
    let hover_tab = |workspace: &mut Workspace, source_tab: &str, dest_tab: &str, x: f64| {
        workspace.send(
            bar,
            bar,
            map(&[
                ("action", Data::from("tab_drop")),
                ("phase", Data::from("over")),
                ("dest", Data::from(dest_tab)),
                ("x", Data::Number(x)),
                (
                    "carry",
                    map(&[
                        ("kind", Data::from("tab")),
                        ("tab", Data::from(source_tab)),
                        ("scope", Data::from("tabs:main")),
                    ]),
                ),
            ]),
        );
        format!("{:?}", workspace.slot(bar).unwrap().view().unwrap()).contains("tabs-drop")
    };
    assert!(
        !hover_tab(&mut workspace, tab1, tab2, 0.1),
        "dragging tab 1 onto left half of tab 2 is a no-op"
    );
    assert!(
        !hover_tab(&mut workspace, tab2, tab1, 0.9),
        "dragging tab 2 onto right half of tab 1 is a no-op"
    );
    assert!(
        hover_tab(&mut workspace, tab2, tab1, 0.1),
        "dragging tab 2 onto left half of tab 1 reorders tabs"
    );
}

#[test]
fn detaching_original_pane_from_three_pane_split_keeps_unique_tab_ids_and_dedups_open_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    let bar = "shell/tabbed#main";

    // Build a 3-pane split (main-1, main-2, main-4).
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("row"))]));
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("column"))]));
    assert_eq!(tab_ids(&memory), ["main-1"]);

    // Tear the original pane (main-1) off onto `+`: the remaining 2-pane tab
    // must re-key to a surviving pane id so both tabs have distinct IDs.
    workspace.send(
        bar,
        bar,
        map(&[
            ("action", Data::from("tab_drop")),
            ("phase", Data::from("drop")),
            (
                "carry",
                map(&[
                    ("pane", Data::from("main-1")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    let ids = tab_ids(&memory);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "detached tab must not collide: {ids:?}");
    assert_eq!(ids[1], "main-1");
    assert_eq!(selected_tab(&memory).get("id"), Some(&Data::from("main-1")));

    // Open a markdown file, merge it into the split tab, then ask to open the
    // same file again: it must select & focus the existing pane rather than
    // opening a duplicate editor tab.
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("open", Data::from("README.md")),
            ("root", Data::from("/tmp/proj")),
        ]),
    );
    let after_open = tab_ids(&memory);
    assert_eq!(after_open.len(), 3);
    let md_tab_id = after_open[2].clone();
    // Select the first split tab, then merge the markdown tab into it.
    workspace.send(
        bar,
        bar,
        map(&[("select", Data::from(after_open[0].as_str()))]),
    );
    let target_pane = selected_tab(&memory)
        .get("focus")
        .and_then(|v| match v {
            Data::String(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap();
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("drop")),
            ("target", Data::from(target_pane)),
            ("x", Data::Number(0.9)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from(md_tab_id.as_str())),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    assert_eq!(tab_ids(&memory).len(), 2);

    // Switch to the other tab (`main-1`), then re-open README.md: must jump
    // back to the split tab and focus `md_tab_id` instead of adding a 3rd tab.
    workspace.send(bar, bar, map(&[("select", Data::from("main-1"))]));
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("open", Data::from("README.md")),
            ("root", Data::from("/tmp/proj")),
        ]),
    );
    assert_eq!(
        tab_ids(&memory).len(),
        2,
        "must not open a duplicate editor tab"
    );
    let focused_tab = selected_tab(&memory);
    assert_eq!(focused_tab.get("focus"), Some(&Data::from(md_tab_id)));
}

#[test]
fn three_pane_edge_moves_and_crafted_drag_messages_are_handled_safely() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    let bar = "shell/tabbed#main";

    // Build a 3-pane horizontal split: row(a, row(b, c)).
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("row"))]));
    workspace.send(SHELL, SHELL, map(&[("split", Data::from("row"))]));
    let tab = selected_tab(&memory);
    let Some(Data::Map(split_root)) = tab.get("root") else {
        panic!("expected split root: {tab:?}");
    };
    let leaf_id = |node: &Data| match node {
        Data::Map(m) => match m.get("id") {
            Some(Data::String(id)) => id.clone(),
            other => panic!("expected leaf id: {other:?}"),
        },
        other => panic!("expected map node: {other:?}"),
    };
    let a = leaf_id(split_root.get("a").unwrap());
    let Some(Data::Map(right_split)) = split_root.get("b") else {
        panic!("expected nested right split: {split_root:?}");
    };
    assert_eq!(right_split.get("kind"), Some(&Data::from("row")));
    let b = leaf_id(right_split.get("a").unwrap());
    let c = leaf_id(right_split.get("b").unwrap());

    // Hovering `a` over `b`'s left edge previews a leaf-local left-half drop
    // (width 0.5 on `b`, not a tree-wide 0.25 50/50 overlay and not a 1.0 swap).
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("over")),
            ("target", Data::from(b.as_str())),
            ("x", Data::Number(0.05)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("pane", Data::from(a.as_str())),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    let hover_view = format!("{:?}", workspace.slot("editor").unwrap().view().unwrap());
    assert!(hover_view.contains("split-tree-drop"), "{hover_view}");
    assert!(
        hover_view.contains(
            "Area { left: Some(0.0), top: Some(0.0), width: Some(0.5), height: Some(1.0) }"
        ),
        "3-pane edge hover should use leaf-local left-half cue: {hover_view}"
    );
    assert!(
        !hover_view.contains("width: Some(0.25)"),
        "3-pane edge hover must not assume 50/50 tree-wide divider positions: {hover_view}"
    );

    // Dropping `a` onto `b`'s left edge regroups row(a, row(b, c)) into
    // row(row(a, b), c) rather than collapsing into a swap.
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("drop")),
            ("target", Data::from(b.as_str())),
            ("x", Data::Number(0.05)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("pane", Data::from(a.as_str())),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );
    let after = selected_tab(&memory);
    let Some(Data::Map(after_root)) = after.get("root") else {
        panic!("expected split root after regroup: {after:?}");
    };
    assert_eq!(after_root.get("kind"), Some(&Data::from("row")));
    let Some(Data::Map(left_split)) = after_root.get("a") else {
        panic!("expected regrouped row(a, b) on the left: {after_root:?}");
    };
    assert_eq!(left_split.get("kind"), Some(&Data::from("row")));
    assert_eq!(leaf_id(left_split.get("a").unwrap()), a);
    assert_eq!(leaf_id(left_split.get("b").unwrap()), b);
    assert_eq!(leaf_id(after_root.get("b").unwrap()), c);

    // Crafted drag/move messages with wrong coordinate or field types must be
    // ignored safely without crashing either the shell tab strip or editor.
    let crafted_carry = map(&[
        ("kind", Data::from("tab")),
        ("tab", Data::from("main-1")),
        ("scope", Data::from("tabs:main")),
    ]);
    for phase in ["over", "drop", "leave"] {
        workspace.send(
            bar,
            bar,
            map(&[
                ("action", Data::from("tab_drop")),
                ("phase", Data::from(phase)),
                ("dest", Data::Number(42.0)),
                ("x", Data::from("0.5")),
                ("carry", crafted_carry.clone()),
            ]),
        );
        workspace.send(
            bar,
            bar,
            map(&[
                ("action", Data::from("pane_drop")),
                ("phase", Data::from(phase)),
                ("target", Data::from(b.as_str())),
                ("x", Data::from("0.1")),
                ("y", Data::from("bad")),
                (
                    "carry",
                    map(&[
                        ("pane", Data::from(a.as_str())),
                        ("scope", Data::from("tabs:main")),
                    ]),
                ),
            ]),
        );
        workspace.send(
            "editor",
            "editor",
            map(&[
                ("action", Data::from("pane_drop")),
                ("phase", Data::from(phase)),
                ("target", Data::from(b.as_str())),
                ("x", Data::from("0.1")),
                ("y", Data::from("bad")),
                (
                    "carry",
                    map(&[
                        ("pane", Data::from(a.as_str())),
                        ("scope", Data::from("tabs:main")),
                    ]),
                ),
            ]),
        );
    }
    workspace.send(
        bar,
        bar,
        map(&[(
            "pane_move",
            map(&[
                ("source", Data::Number(1.0)),
                ("target", Data::from(b.as_str())),
            ]),
        )]),
    );
    workspace.send(
        bar,
        bar,
        map(&[(
            "tab_into_pane",
            map(&[
                ("source_tab", Data::Bool(true)),
                ("target", Data::from(b.as_str())),
            ]),
        )]),
    );
    workspace.send(
        bar,
        bar,
        map(&[(
            "pane_move",
            map(&[
                ("source", Data::from(a.as_str())),
                ("target", Data::from(b.as_str())),
                ("zone", Data::from("bogus")),
            ]),
        )]),
    );
    workspace.send(
        bar,
        bar,
        map(&[
            ("split", Data::from("row")),
            ("at", Data::Number(123.0)),
            ("kind", map(&[])),
        ]),
    );
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("close_pane", Data::from("nonexistent")),
            ("close", Data::from("main-1")),
        ]),
    );
    assert!(
        workspace.problems().is_empty(),
        "crafted messages must not error: {:?}",
        workspace.problems()
    );
    assert_eq!(tab_ids(&memory).len(), 1);
}

#[test]
fn shared_tabs_topic_redacts_background_panes_urls_and_shell_titles() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(root.as_path(), false, Some(Box::new(memory.clone())));
    let bar = "shell/tabbed#main";

    // Open a browser tab, report a sensitive URL + title on it, then merge it
    // beside the terminal pane (`main-1`).
    workspace.send(bar, bar, map(&[("pick", Data::from("component:browser"))]));
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("tab_report", Data::from("main-2")),
            (
                "url",
                Data::from("https://secret.example/oauth?token=topsecret"),
            ),
            ("title", Data::from("Secret Dashboard")),
        ]),
    );
    workspace.send(bar, bar, map(&[("select", Data::from("main-1"))]));
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("action", Data::from("pane_drop")),
            ("phase", Data::from("drop")),
            ("target", Data::from("main-1")),
            ("x", Data::Number(0.9)),
            ("y", Data::Number(0.5)),
            (
                "carry",
                map(&[
                    ("kind", Data::from("tab")),
                    ("tab", Data::from("main-2")),
                    ("scope", Data::from("tabs:main")),
                ]),
            ),
        ]),
    );

    // Focus the terminal pane and send shell folder + sensitive shell-set title.
    workspace.send(bar, bar, map(&[("focus_pane", Data::from("main-1"))]));
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("tab_report", Data::from("main-1")),
            ("event", Data::from("folder")),
            ("path", Data::from("/tmp/work")),
        ]),
    );
    workspace.send(
        "editor",
        "editor",
        map(&[
            ("tab_report", Data::from("main-1")),
            ("event", Data::from("title")),
            ("title", Data::from("login --token hunter2")),
        ]),
    );

    // The shared persisted `tabs/main` topic must only carry a trimmed public
    // summary — never split pane maps, background browser URLs, or shell titles.
    let topic = workspace
        .topic("tabs/main")
        .cloned()
        .expect("tabs/main topic");
    let persisted = memory
        .0
        .borrow()
        .0
        .get("topic:tabs/main")
        .cloned()
        .expect("persisted tabs/main topic");
    for snapshot in [&topic, &persisted] {
        let rendered = format!("{snapshot:?}");
        assert!(!rendered.contains("panes"), "leaked panes map: {rendered}");
        assert!(
            !rendered.contains("secret.example"),
            "leaked URL: {rendered}"
        );
        assert!(
            !rendered.contains("topsecret"),
            "leaked query token: {rendered}"
        );
        assert!(
            !rendered.contains("Secret Dashboard"),
            "leaked bg title: {rendered}"
        );
        assert!(
            !rendered.contains("hunter2"),
            "leaked shell title: {rendered}"
        );
        assert!(
            rendered.contains("work"),
            "expected safe folder title: {rendered}"
        );
    }

    // Meanwhile `editor` received the full split tab directly and still draws both panes.
    let tab = selected_tab(&memory);
    assert!(
        tab.contains_key("panes"),
        "editor should still hold panes: {tab:?}"
    );
    let editor_view = format!("{:?}", workspace.slot("editor").unwrap().view().unwrap());
    assert!(editor_view.contains("Secret Dashboard"), "{editor_view}");
}
