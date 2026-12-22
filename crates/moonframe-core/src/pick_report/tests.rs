use {
    super::{PickReport, Sends, click, typed},
    crate::{Action, Data, Workspace},
};

#[test]
fn a_click_says_what_it_sends_on_one_line() {
    let action = Action::Send {
        to: Some("status".to_owned()),
        msg: Data::map([("open", Data::from("settings")), ("at", Data::Integer(2))]),
    };
    assert_eq!(
        click(&action),
        "a click sends { at = 2, open = \"settings\", } to status's update"
    );
    assert_eq!(
        click(&Action::Window("devtools".to_owned())),
        "a click opens the mod devtools in its own window"
    );
}

#[test]
fn an_input_says_the_message_update_gets() {
    let (change, submit) = (Data::map([("edit", Data::Bool(true))]), Data::from("save"));
    let said = typed(None, [
        ("change", Some(&change)),
        ("submit", Some(&submit)),
        ("blur", None),
    ])
    .unwrap();
    assert!(
        said.contains(
            "on change sends { caret = \"<caret byte>\", edit = true, value = \"<text>\", }"
        ),
        "{said}"
    );
    assert!(
        said.contains("on submit sends { msg = \"save\", value = \"<text>\", }"),
        "{said}"
    );
}

#[test]
fn what_a_click_sends_to_another_mod_is_read_as_that_mods_values() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path(), false);
    let sends = Sends::Click(Action::Send {
        to: Some("secret".to_owned()),
        msg: Data::from("token"),
    });
    let pick = PickReport {
        element: "button",
        owner: "asker",
        at: "main.luau:3",
        sends: Some(&sends),
        ..PickReport::default()
    };
    // The user's own reader is told; a mod that may not read `secret` is not.
    assert!(
        workspace
            .pick_report(&pick, None)
            .contains("a click sends \"token\" to secret's update")
    );
    assert!(
        !workspace
            .pick_report(&pick, Some("asker"))
            .contains("a click sends")
    );
}

#[test]
fn native_inspection_explains_only_a_current_public_decision() {
    use crate::SHELL;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("main.luau"),
        r#"local MINIMUM = 240
return mod {
    init = function() return 239 end,
    update = function(_, width) return width end,
    view = function(width)
        return ui.row {
            semantic = { action = "docs.open", id = "doc" },
            msg = { open = true },
            layout = ui.width_decision {
                feature = "detail", public = true, prop = width,
                constant = "MINIMUM", minimum = MINIMUM,
            },
            ui.text("Document"),
        }
    end,
}"#,
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    let pick = PickReport {
        owner: SHELL,
        element: "row",
        ..PickReport::default()
    };
    let inspect = |ws: &Workspace| {
        let node = ws.slot(SHELL).unwrap().view().unwrap();
        ws.inspector_action(SHELL, node).unwrap()
    };
    assert!(ws.capture_pick_revision(SHELL).is_none());
    let hit = inspect(&ws);
    let report = ws.pick_report_with_action(&pick, None, Some(&hit));
    assert!(report.contains("hide detail"), "{report}");
    assert!(report.contains("239 < 240 pt"));
    assert!(report.contains("Minimum declared on line 1."));
    assert!(
        !ws.pick_report_with_action(&pick, Some("stranger"), Some(&hit))
            .contains("layout rule")
    );
    ws.send(SHELL, SHELL, Data::Integer(240));
    assert!(
        !ws.pick_report_with_action(&pick, None, Some(&hit))
            .contains("layout rule")
    );
    let fresh = inspect(&ws);
    assert!(
        ws.pick_report_with_action(&pick, None, Some(&fresh))
            .contains("show detail")
    );
}

#[test]
fn layout_reply_is_exact_local_current_and_only_for_its_asker() {
    use crate::{Node, SHELL};
    const FIXTURE: &str = include_str!("../../fixtures/inspect-layout.luau");
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("mods/peer");
    std::fs::create_dir_all(&peer).unwrap();
    std::fs::write(peer.join("main.luau"), FIXTURE).unwrap();
    std::fs::write(dir.path().join("main.luau"), FIXTURE).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    let stamp = |ws: &Workspace, owner: &str| {
        let Node::Stack(stack) = ws.slot(owner).unwrap().view().unwrap() else {
            panic!("fixture did not draw");
        };
        ws.inspector_action(owner, &stack.children[1]).unwrap()
    };
    let state = |ws: &Workspace, owner: &str| ws.slot(owner).unwrap().state().unwrap().unwrap();
    let reply = |ws: &Workspace, owner: &str| state(ws, owner).get("answer").unwrap().clone();
    let miss = |owner: &str| {
        Data::map([
            ("asker", Data::from(owner)),
            ("picking", Data::Bool(false)),
            ("picked", Data::Bool(false)),
        ])
    };
    let success = |owner: &str| {
        Data::map([
            ("asker", Data::from(owner)),
            ("picking", Data::Bool(false)),
            ("picked", Data::Bool(true)),
            ("mod", Data::from(owner)),
            (
                "target",
                Data::map([
                    ("action", Data::from("studio.select")),
                    ("id", Data::from("second")),
                ]),
            ),
        ])
    };
    let peer_draw = stamp(&ws, "peer");
    ws.finish_layout_pick(SHELL, Some(("peer", &peer_draw)));
    assert_eq!(reply(&ws, SHELL), miss(SHELL));
    assert!(state(&ws, "peer").get("answer").is_none());
    ws.finish_layout_pick("peer", Some(("peer", &peer_draw)));
    assert_eq!(reply(&ws, "peer"), success("peer"));
    assert_eq!(reply(&ws, SHELL), miss(SHELL));

    let shell_draw = stamp(&ws, SHELL);
    ws.finish_layout_pick(SHELL, Some((SHELL, &shell_draw)));
    assert_eq!(reply(&ws, SHELL), success(SHELL));
    // A redraw with the very same ID is still a different pick.
    ws.finish_layout_pick(SHELL, Some((SHELL, &shell_draw)));
    assert_eq!(reply(&ws, SHELL), miss(SHELL));
    for id in ["private", "repeat", "absent"] {
        let mut candidate = stamp(&ws, SHELL);
        candidate.1.id = id.into();
        ws.finish_layout_pick(SHELL, Some((SHELL, &candidate)));
        assert_eq!(reply(&ws, SHELL), miss(SHELL));
    }
    ws.finish_layout_pick(SHELL, None);
    assert_eq!(reply(&ws, SHELL), miss(SHELL));
    assert_eq!(state(&ws, SHELL).get("opened"), Some(&Data::Integer(0)));
}

#[test]
fn pick_report_causal_includes_bounds_clip_style_and_cause_for_authorized_readers() {
    use crate::{LayoutObservation, SHELL};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                [".tree-row:selected"] = { background = "accent/20", color = "accent" },
            },
        }"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { on = true } end,
            update = function(s, msg) if msg == "flip" then s.on = not s.on end end,
            view = function(s)
                return ui.row {
                    class = "tree-row",
                    selected = s.on,
                    msg = "flip",
                    semantic = { action = "pick", id = "row-a" },
                    ui.text "Title",
                }
            end,
        }"#,
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.trace_view(SHELL, true));
    ws.send(SHELL, SHELL, Data::from("flip"));
    ws.send(SHELL, SHELL, Data::from("flip"));

    let node = ws.slot(SHELL).unwrap().view().unwrap();
    let hit = ws.inspector_action(SHELL, node).unwrap();
    let mut obs = LayoutObservation::from_rects("rune", [0., 0., 220., 24.], [0., 0., 160., 24.]);
    obs.label_clipped = Some(true);
    obs.focused = Some(false);

    let pick = PickReport {
        owner: SHELL,
        element: "row.tree-row",
        ..PickReport::default()
    };
    let report = ws.pick_report_causal(&pick, None, Some(&hit), Some(&obs));
    assert!(report.contains("layout (rune):"), "{report}");
    assert!(report.contains("clipped: right"), "{report}");
    assert!(report.contains("label clipped"), "{report}");
    assert!(report.contains("winning style:"), "{report}");
    assert!(report.contains(".tree-row:selected"), "{report}");
    assert!(report.contains(&hit.0), "{report}");
    assert!(report.contains("ancestry:"), "{report}");
    assert!(report.contains("presentation"), "{report}");
    assert!(!report.contains("allocated_bounds"), "{report}");
    assert!(!report.contains("winning_style"), "{report}");

    // Unauthorized stranger receives neither causal provenance nor layout details.
    let denied = ws.pick_report_causal(&pick, Some("stranger"), Some(&hit), Some(&obs));
    assert!(!denied.contains("winning style:"), "{denied}");
    assert!(!denied.contains("layout (rune):"), "{denied}");
}
