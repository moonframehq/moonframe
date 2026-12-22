use {
    crate::{
        ActionError, ActionPermission, ActionScope, CaptureError, CaptureGrant, Data,
        LayoutConstraints, LayoutHit, LayoutObservation, ListWindow, SHELL, SemanticAction,
        StyleTier, Workspace,
        perf::{ProviderInput, ProviderRevision},
    },
    std::{fs, time::Instant},
};

const READ: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Read,
};

fn target(action: &str, id: &str) -> SemanticAction {
    SemanticAction {
        action: action.into(),
        id: id.into(),
    }
}

#[test]
fn style_provenance_tracks_full_cascade_inline_props_and_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("components/chip")).unwrap();
    fs::write(
        dir.path().join("components/chip/main.luau"),
        r#"return component {
            styles = {
                row = { gap = 2, opacity = 0.8 },
                [".tree-row"] = { background = "card", color = "muted-foreground" },
            },
            view = function() return ui.text "chip" end,
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                [".tree-row"] = { background = "secondary", padding = 6 },
                [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                [".tree-row:hover"] = { background = "list-hover" },
                [".tree-row:focus"] = { border_color = "accent" },
            },
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            styles = {
                row = { gap = 4 },
                [".tree-row"] = { radius = 6, background = "muted" },
                [".custom"] = { weight = "semibold" },
            },
            view = function()
                return ui.row {
                    class = "tree-row custom",
                    selected = true,
                    padding = "large",
                    style = { opacity = 0.95 },
                    msg = "pick",
                    semantic = { action = "row.pick", id = "a" },
                    ui.text { "Hello", weight = "bold" },
                }
            end,
        }"#,
    )
    .unwrap();

    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    let act = target("row.pick", "a");

    // 1. With focus observed true (as Rune provides) and full layout observation:
    let mut obs = LayoutObservation::from_rects("rune", [0., 0., 240., 28.], [0., 0., 240., 28.]);
    obs.focused = Some(true);
    let exp = ws
        .explain_causal(SHELL, READ, &act, &rev, None, true, Some(&obs))
        .unwrap();

    let winner = |prop: &str| {
        exp.style
            .winners
            .iter()
            .find(|w| w.property == prop)
            .unwrap_or_else(|| panic!("missing winner for {prop}: {:?}", exp.style.winners))
    };

    // Mod `row` overrides Component `row` on `gap`.
    assert_eq!(winner("gap").origin.tier, StyleTier::Mod);
    assert_eq!(winner("gap").origin.selector, "row");
    assert_eq!(winner("gap").value, "4px");

    // Mod `.tree-row` sets `radius`.
    assert_eq!(winner("radius").origin.tier, StyleTier::Mod);
    assert_eq!(winner("radius").origin.selector, ".tree-row");

    // Stylesheet `.tree-row:selected` beats Stylesheet `.tree-row` and Mod `.tree-row` on `background` & `color`.
    assert_eq!(winner("background").origin.tier, StyleTier::Stylesheet);
    assert_eq!(winner("background").origin.selector, ".tree-row:selected");
    assert_eq!(winner("background").value, "accent/20");
    assert_eq!(winner("color").origin.tier, StyleTier::Stylesheet);
    assert_eq!(winner("color").origin.selector, ".tree-row:selected");

    // Stylesheet `.tree-row:focus` applies when `focused == Some(true)`.
    assert_eq!(winner("border_color").origin.tier, StyleTier::Stylesheet);
    assert_eq!(winner("border_color").origin.selector, ".tree-row:focus");

    // Mod `.custom` sets `weight`.
    assert_eq!(winner("weight").origin.tier, StyleTier::Mod);
    assert_eq!(winner("weight").origin.selector, ".custom");

    // Inline `style = { opacity = 0.95 }` beats Component `row` `opacity = 0.8`.
    assert_eq!(winner("opacity").origin.tier, StyleTier::Inline);
    assert_eq!(winner("opacity").origin.selector, "style");

    // Prop `padding = "large"` beats Stylesheet `.tree-row` `padding = 6`.
    assert_eq!(winner("padding").origin.tier, StyleTier::Prop);
    assert_eq!(winner("padding").origin.selector, "prop.padding");

    // Hover rule recorded separately and keeps `hover_state` in unknown.
    assert!(
        exp.style
            .hover_rules
            .iter()
            .any(|r| r.selector == ".tree-row:hover")
    );
    assert!(exp.unknown.iter().any(|u| u == "hover_state"));
    assert!(!exp.unknown.iter().any(|u| u == "winning_style"));
    assert!(!exp.unknown.iter().any(|u| u == "allocated_bounds"));
    assert!(!exp.unknown.iter().any(|u| u == "focus_state"));
    assert!(exp.unknown.iter().any(|u| u == "presentation"));

    // 2. Child `ui.text` inherits `color` from selected parent row while its own `weight = "bold"` wins as Prop.
    let root = ws.slot(SHELL).unwrap().view().unwrap();
    let crate::Node::Stack(stack) = root else {
        panic!("expected root stack");
    };
    let text_node = &stack.children[0];
    let child_exp = ws
        .explain_causal_node(SHELL, &rev, text_node, &[root], true, None)
        .unwrap();
    let color = child_exp
        .style
        .winners
        .iter()
        .find(|w| w.property == "color")
        .unwrap();
    assert!(color.inherited);
    assert_eq!(color.origin.selector, ".tree-row:selected");
    assert_eq!(color.value, "accent");
    let weight = child_exp
        .style
        .winners
        .iter()
        .find(|w| w.property == "weight")
        .unwrap();
    assert!(!weight.inherited);
    assert_eq!(weight.origin.tier, StyleTier::Prop);
    assert_eq!(weight.value, "bold");
    // Non-inheritable `background` must NOT leak onto child text.
    assert!(
        !child_exp
            .style
            .winners
            .iter()
            .any(|w| w.property == "background")
    );
    // Without a LayoutObservation, `allocated_bounds` stays unknown.
    assert!(child_exp.unknown.iter().any(|u| u == "allocated_bounds"));
    assert!(child_exp.unknown.iter().any(|u| u == "focus_state"));
}

#[test]
fn causal_redacts_private_classes_keys_and_occluders_when_public() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                [".secret-row:selected"] = { color = "danger" },
            },
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            view = function(_, app)
                return ui.row {
                    class = "selected secret-row",
                    selected = app.secret_flag == true,
                    msg = "secret-msg",
                    semantic = { action = "pick", id = "row-1" },
                    ui.text "Secret label",
                }
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.trace_view(SHELL, true));
    ws.set_host("secret_flag", Data::Bool(true));
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    let act = target("pick", "row-1");

    let mut obs = LayoutObservation::from_rects("gpui", [0., 0., 100., 20.], [0., 0., 80., 20.]);
    obs.occluded = true;
    obs.occluded_by = Some("overlay.secret-dialog".to_owned());

    let public = ws
        .explain_causal(SHELL, READ, &act, &rev, None, false, Some(&obs))
        .unwrap();
    let serialized = format!("{:?}", public.data());
    for leak in ["secret-row", "secret_flag", "secret-msg", "secret-dialog"] {
        assert!(!serialized.contains(leak), "leaked {leak} in {serialized}");
    }
    assert!(public.style.classes_omitted);
    assert!(
        public
            .style
            .winners
            .iter()
            .any(|w| w.property == "color" && w.origin.selector == ".<private>:selected")
    );
    assert_eq!(public.cause.app_key, None);
    assert_eq!(
        public
            .data()
            .get("observed")
            .unwrap()
            .get("allocated_bounds")
            .unwrap()
            .get("occluded_by"),
        Some(&Data::from("<private>"))
    );
}

#[test]
fn cause_ancestry_binds_provider_revisions_and_rejects_stale_revisions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { clicks = 0 } end,
            update = function(state, msg)
                if msg == "bump" then state.clicks += 1 end
            end,
            view = function(state, app)
                return ui.button {
                    tostring(state.clicks) .. ":" .. tostring(app.files or 0),
                    msg = "bump",
                    semantic = { action = "counter.bump", id = "main" },
                }
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    let act = target("counter.bump", "main");

    // Before tracing is enabled, update_ancestry stays honestly unknown.
    let rev0 = ws.view_actions(SHELL, READ).unwrap().revision;
    let untraced = ws
        .explain_causal(SHELL, READ, &act, &rev0, None, true, None)
        .unwrap();
    assert_eq!(untraced.cause.draw_cause_kind, Some("first"));
    assert!(!untraced.cause.history_recorded);
    assert!(untraced.unknown.iter().any(|u| u == "update_ancestry"));

    // Enable tracing, deliver a provider revision, then an update message.
    assert!(ws.trace_view(SHELL, true));
    let provider_rev = ProviderRevision {
        request: 7,
        generation: 3,
    };
    ws.set_host_input(
        "files",
        Data::Integer(42),
        Some(ProviderInput::from(provider_rev)),
    );
    let rev1 = ws.view_actions(SHELL, READ).unwrap().revision;
    let after_provider = ws
        .explain_causal(SHELL, READ, &act, &rev1, None, false, None)
        .unwrap();
    assert_eq!(after_provider.cause.draw_cause_kind, Some("app"));
    assert_eq!(after_provider.cause.app_key.as_deref(), Some("files"));
    assert!(after_provider.cause.history_recorded);
    assert!(
        !after_provider
            .unknown
            .iter()
            .any(|u| u == "update_ancestry")
    );
    assert!(after_provider.cause.ancestry.iter().any(|step| {
        step.kind == "draw"
            && step.cause_kind == Some("app")
            && step.provider_request == Some(7)
            && step.provider_generation == Some(3)
    }));
    assert!(
        after_provider
            .cause
            .provider_inputs
            .iter()
            .any(|dep| { dep.key == "files" && dep.request == 7 && dep.generation == 3 })
    );

    // Old revision is rejected as Stale.
    assert_eq!(
        ws.explain_causal(SHELL, READ, &act, &rev0, None, true, None),
        Err(ActionError::Stale)
    );

    // Send an update message and verify update -> draw ancestry.
    ws.send(SHELL, SHELL, Data::from("bump"));
    let rev2 = ws.view_actions(SHELL, READ).unwrap().revision;
    let after_update = ws
        .explain_causal(SHELL, READ, &act, &rev2, None, true, None)
        .unwrap();
    assert_eq!(after_update.cause.draw_cause_kind, Some("update"));
    let kinds: Vec<&str> = after_update.cause.ancestry.iter().map(|s| s.kind).collect();
    assert!(kinds.ends_with(&["update", "draw"]), "{kinds:?}");
    assert_eq!(
        ws.explain_causal(SHELL, READ, &act, &rev1, None, true, None),
        Err(ActionError::Stale)
    );
}

#[test]
fn explain_causal_hit_resolves_private_layout_hit_and_rejects_stale() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"local MIN = 240
return mod {
    init = function() return 220 end,
    update = function(_, w) return w end,
    styles = {
        [".row-card"] = { background = "card" },
    },
    view = function(w)
        return ui.row {
            class = "row-card",
            layout = ui.width_decision {
                feature = "size", public = true, prop = w,
                constant = "MIN", minimum = MIN,
            },
            ui.text "README.md",
        }
    end,
}"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    let node = ws.slot(SHELL).unwrap().view().unwrap();
    let hit = LayoutHit::record(&ws, SHELL, node).unwrap();
    let grant = CaptureGrant {
        owner: SHELL,
        inputs: &[],
    };
    let obs = LayoutObservation::from_rects("gpui", [0., 0., 220., 24.], [0., 0., 220., 24.]);
    let exp = ws
        .explain_causal_hit(&hit, grant, true, Some(&obs))
        .unwrap();
    assert!(
        exp.style
            .winners
            .iter()
            .any(|w| w.property == "background" && w.origin.selector == ".row-card")
    );
    assert_eq!(
        exp.data()
            .get("declared")
            .unwrap()
            .get("layout")
            .unwrap()
            .get("shown"),
        Some(&Data::Bool(false))
    );
    assert!(!exp.unknown.iter().any(|u| u == "winning_style"));
    assert!(!exp.unknown.iter().any(|u| u == "allocated_bounds"));
    assert!(exp.unknown.iter().any(|u| u == "presentation"));

    // Updating the view invalidates the hit immediately.
    ws.send(SHELL, SHELL, Data::Integer(260));
    assert!(matches!(
        ws.explain_causal_hit(&hit, grant, true, Some(&obs)),
        Err(CaptureError::Stale)
    ));
}

#[test]
fn state_override_matching_resting_value_still_wins_over_earlier_state() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                [".tree-row"] = { color = "danger" },
                [".tree-row:selected"] = { color = "accent" },
                [".tree-row:focus"] = { color = "danger" },
            },
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            view = function()
                return ui.row {
                    class = "tree-row",
                    selected = true,
                    msg = "pick",
                    semantic = { action = "row.pick", id = "1" },
                    ui.text "Active row",
                }
            end,
        }"#,
    )
    .unwrap();

    let ws = Workspace::open(dir.path(), false);
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    let act = target("row.pick", "1");
    let mut obs = LayoutObservation::from_rects("gpui", [0., 0., 200., 24.], [0., 0., 200., 24.]);
    obs.focused = Some(true);

    let exp = ws
        .explain_causal(SHELL, READ, &act, &rev, None, true, Some(&obs))
        .unwrap();
    let color = exp
        .style
        .winners
        .iter()
        .find(|w| w.property == "color")
        .expect("color winner");
    assert_eq!(color.origin.selector, ".tree-row:focus");
    assert_eq!(color.value, "danger");
}

#[test]
#[ignore = "micro-benchmark: cargo test --release -p moonframe-core causal_introspection_bench -- --ignored --nocapture"]
fn causal_introspection_bench() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("style.luau"),
        r#"return style {
            rules = {
                row = { padding = 4, gap = 6 },
                [".tree-row"] = { background = "card", radius = 6 },
                [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                [".tree-row:hover"] = { background = "list-hover" },
            },
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { selected = 1 } end,
            update = function(state, msg) state.selected = msg end,
            view = function(state)
                local rows = {}
                for i = 1, 64 do
                    table.insert(rows, ui.row {
                        class = "tree-row",
                        selected = i == state.selected,
                        msg = i,
                        semantic = { action = "pick", id = tostring(i) },
                        ui.text { "Row " .. tostring(i) },
                    })
                end
                return ui.column(rows)
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    let act = target("pick", "1");
    let obs = LayoutObservation::from_rects("rune", [0., 0., 260., 24.], [0., 0., 260., 24.]);

    // 1. Inspection-off view redraw cost (median of 11 batches of 200 updates).
    const UPDATE_BATCH: usize = 200;
    let mut off_runs: Vec<f64> = (0..11)
        .map(|b| {
            let start = Instant::now();
            for i in 0..UPDATE_BATCH {
                ws.send(
                    SHELL,
                    SHELL,
                    Data::Integer(((b * UPDATE_BATCH + i) % 64 + 1) as i64),
                );
            }
            start.elapsed().as_secs_f64() * 1e6 / UPDATE_BATCH as f64
        })
        .collect();
    off_runs.sort_by(f64::total_cmp);

    // 2. On-demand explain_causal cost (median of 11 batches of 200 queries).
    ws.send(SHELL, SHELL, Data::Integer(1));
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    const EXPLAIN_BATCH: usize = 200;
    let mut explain_runs: Vec<f64> = (0..11)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..EXPLAIN_BATCH {
                let res = ws
                    .explain_causal(SHELL, READ, &act, &rev, None, false, Some(&obs))
                    .unwrap();
                std::hint::black_box(res.data());
            }
            start.elapsed().as_secs_f64() * 1e6 / EXPLAIN_BATCH as f64
        })
        .collect();
    explain_runs.sort_by(f64::total_cmp);

    println!(
        "inspection_off_update_us={:.2} on_demand_explain_causal_us={:.2}",
        off_runs[off_runs.len() / 2],
        explain_runs[explain_runs.len() / 2]
    );
}

#[test]
fn layout_constraints_explains_max_width_parent_bound_flex_shrink_and_unknown() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            view = function()
                return ui.row {
                    width = 600,
                    padding = "large",
                    gap = "normal",
                    ui.row {
                        width = 100,
                        msg = "a",
                        semantic = { action = "pick", id = "fixed" },
                        ui.text "Fixed",
                    },
                    ui.row {
                        grow = true,
                        max_width = 342,
                        msg = "b",
                        semantic = { action = "pick", id = "clamped-max" },
                        ui.text "Max 342",
                    },
                    ui.row {
                        width = 400,
                        shrink = true,
                        msg = "c",
                        semantic = { action = "pick", id = "shrunk" },
                        ui.text "Shrunk",
                    },
                    ui.row {
                        width = 700,
                        msg = "d",
                        semantic = { action = "pick", id = "parent-bound" },
                        ui.text "Too wide",
                    },
                }
            end,
        }"#,
    )
    .unwrap();

    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;

    // 1. Clamped by max_width = 342 in a 600 px row with 16 px padding -> 568 px available.
    let mut obs_max =
        LayoutObservation::from_rects("gpui", [124., 16., 342., 40.], [124., 16., 342., 40.]);
    obs_max.constraints = Some(LayoutConstraints {
        parent_bounds: Some([0., 0., 600., 80.]),
        parent_direction: Some("row"),
        sibling_count: Some(1),
        sibling_main_sum: Some(100.),
        ..LayoutConstraints::default()
    });
    let exp_max = ws
        .explain_causal(
            SHELL,
            READ,
            &target("pick", "clamped-max"),
            &rev,
            None,
            true,
            Some(&obs_max),
        )
        .unwrap();
    let c = exp_max
        .layout
        .as_ref()
        .unwrap()
        .constraints
        .as_ref()
        .unwrap();
    assert_eq!(c.parent_direction, Some("row"));
    assert_eq!(c.parent_padding, Some([16., 16., 16., 16.]));
    assert_eq!(c.parent_gap, Some(8.));
    assert_eq!(c.parent_available, Some([568., 48.]));
    assert_eq!(c.sibling_count, Some(1));
    assert_eq!(c.sibling_main_sum, Some(100.));
    assert_eq!(c.max_width, Some(342.));
    assert_eq!(c.flex, Some(1.0));
    assert_eq!(c.clamped_by, Some("max_width"));
    assert!(!exp_max.unknown.iter().any(|u| u == "layout_constraints"));
    assert!(
        exp_max
            .data()
            .get("observed")
            .unwrap()
            .get("layout_constraints")
            .unwrap()
            .get("clamped_by")
            == Some(&Data::from("max_width"))
    );

    // 2. Flex shrink: requested 400 + siblings 300 + gaps 16 > 568 available -> shrunk to 252.
    let mut obs_shrink =
        LayoutObservation::from_rects("gpui", [0., 0., 252., 40.], [0., 0., 252., 40.]);
    obs_shrink.constraints = Some(LayoutConstraints {
        parent_bounds: Some([0., 0., 600., 80.]),
        parent_direction: Some("row"),
        sibling_count: Some(2),
        sibling_main_sum: Some(300.),
        ..LayoutConstraints::default()
    });
    let exp_shrink = ws
        .explain_causal(
            SHELL,
            READ,
            &target("pick", "shrunk"),
            &rev,
            None,
            true,
            Some(&obs_shrink),
        )
        .unwrap();
    assert_eq!(
        exp_shrink
            .layout
            .as_ref()
            .unwrap()
            .constraints
            .as_ref()
            .unwrap()
            .clamped_by,
        Some("flex_shrink")
    );

    // 3. Parent bound: requested 700 > 568 available, allocated 568 with 0 siblings.
    let mut obs_parent =
        LayoutObservation::from_rects("gpui", [16., 16., 568., 40.], [16., 16., 568., 40.]);
    obs_parent.constraints = Some(LayoutConstraints {
        parent_bounds: Some([0., 0., 600., 80.]),
        parent_direction: Some("row"),
        sibling_count: Some(0),
        sibling_main_sum: Some(0.),
        ..LayoutConstraints::default()
    });
    let exp_parent = ws
        .explain_causal(
            SHELL,
            READ,
            &target("pick", "parent-bound"),
            &rev,
            None,
            true,
            Some(&obs_parent),
        )
        .unwrap();
    assert_eq!(
        exp_parent
            .layout
            .as_ref()
            .unwrap()
            .constraints
            .as_ref()
            .unwrap()
            .clamped_by,
        Some("parent_bound")
    );

    // 4. Honest non-clamp: requested 100, allocated 100 -> clamped_by is None!
    let mut obs_fixed =
        LayoutObservation::from_rects("gpui", [16., 16., 100., 40.], [16., 16., 100., 40.]);
    obs_fixed.constraints = Some(LayoutConstraints {
        parent_bounds: Some([0., 0., 600., 80.]),
        parent_direction: Some("row"),
        sibling_count: Some(1),
        sibling_main_sum: Some(200.),
        ..LayoutConstraints::default()
    });
    let exp_fixed = ws
        .explain_causal(
            SHELL,
            READ,
            &target("pick", "fixed"),
            &rev,
            None,
            true,
            Some(&obs_fixed),
        )
        .unwrap();
    assert_eq!(
        exp_fixed
            .layout
            .as_ref()
            .unwrap()
            .constraints
            .as_ref()
            .unwrap()
            .clamped_by,
        None
    );

    // 5. Missing parent geometry -> layout_constraints stays honestly in unknown.
    let obs_no_parent =
        LayoutObservation::from_rects("gpui", [0., 0., 100., 40.], [0., 0., 100., 40.]);
    let exp_no_parent = ws
        .explain_causal(
            SHELL,
            READ,
            &target("pick", "fixed"),
            &rev,
            None,
            true,
            Some(&obs_no_parent),
        )
        .unwrap();
    assert!(
        exp_no_parent
            .unknown
            .iter()
            .any(|u| u == "layout_constraints")
    );
    assert!(
        exp_no_parent
            .data()
            .get("observed")
            .unwrap()
            .get("layout_constraints")
            .is_none()
    );
}

#[test]
fn redraw_summary_counts_storm_row_refreshes_state_key_diffs_and_redacts_publicly() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function() return { secret_clicks = 0, secret_token = "s3cr3t-val", extra = nil } end,
            update = function(state, msg)
                if msg == "bump" then
                    state.secret_clicks += 1
                elseif msg == "both" then
                    state.secret_clicks += 1
                    state.extra = "added"
                elseif msg == "drop_extra" then
                    state.extra = nil
                end
            end,
            view = function(state, app)
                local _ = app.files
                local _ = app.private_feed
                return ui.column {
                    ui.button {
                        "Bump " .. tostring(state.secret_clicks),
                        msg = "bump",
                        semantic = { action = "counter.bump", id = "btn" },
                    },
                    ui.list {
                        id = "items",
                        count = 200,
                        row_height = 20,
                        row = function(i)
                            return ui.text { "Row " .. tostring(i) }
                        end,
                    },
                }
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let act = target("counter.bump", "btn");

    // Tracing off -> redraw_summary is None (zero allocation / zero diff overhead).
    let rev0 = ws.view_actions(SHELL, READ).unwrap().revision;
    let off = ws
        .explain_causal(SHELL, READ, &act, &rev0, None, true, None)
        .unwrap();
    assert!(off.cause.redraw_summary.is_none());
    assert!(
        off.data()
            .get("observed")
            .unwrap()
            .get("redraw_summary")
            .is_none()
    );

    // Turn on opt-in tracing and simulate a mixed redraw storm:
    // - 2 state-changing updates ("bump", "both")
    // - 1 key-removal update ("drop_extra")
    // - 2 unchanged updates ("noop")
    // - 2 public `files` invalidations + 1 private `private_feed` invalidation
    // - 1 scoped list row refresh (`set_list_window`)
    assert!(ws.trace_view(SHELL, true));
    ws.send(SHELL, SHELL, Data::from("bump"));
    ws.send(SHELL, SHELL, Data::from("noop"));
    ws.send(SHELL, SHELL, Data::from("both"));
    ws.send(SHELL, SHELL, Data::from("noop"));
    ws.send(SHELL, SHELL, Data::from("drop_extra"));
    ws.set_host("files", Data::Integer(1));
    ws.set_host("files", Data::Integer(2));
    ws.set_host("private_feed", Data::from("top-secret-payload"));
    assert!(ws.set_list_window(SHELL, "items", ListWindow { start: 80, len: 20 }));

    let rev = ws.view_actions(SHELL, READ).unwrap().revision;

    // 1. Developer mode (`include_private = true`): exposes top-level key names (never values!).
    let dev = ws
        .explain_causal(SHELL, READ, &act, &rev, None, true, None)
        .unwrap();
    let rs = dev.cause.redraw_summary.as_ref().expect("redraw summary");
    assert_eq!(rs.updates, 5);
    assert_eq!(rs.unchanged_updates, 2);
    assert_eq!(rs.draws, 8);
    assert_eq!(rs.row_refreshes, 1);
    assert_eq!(rs.by_cause.get("update"), Some(&5));
    assert_eq!(rs.by_cause.get("app"), Some(&3));
    assert_eq!(rs.by_cause.get("rows"), Some(&1));
    assert_eq!(rs.changed_key_count, 2);
    assert_eq!(rs.last_changed_key_count, 1);
    assert_eq!(rs.last_changed_state_keys, vec!["extra"]);
    assert!(!rs.state_keys_redacted);
    assert!(
        rs.changed_state_keys
            .iter()
            .any(|(k, c)| k == "secret_clicks" && *c == 2)
    );
    assert!(
        rs.changed_state_keys
            .iter()
            .any(|(k, c)| k == "extra" && *c == 2)
    );
    assert_eq!(rs.top_invalidating_inputs, vec![
        ("files".to_owned(), 2),
        ("private_feed".to_owned(), 1)
    ]);
    // State values are NEVER serialized even in developer mode.
    let dev_serialized = format!("{:?}", dev.data());
    assert!(!dev_serialized.contains("s3cr3t-val"));
    assert!(!dev_serialized.contains("top-secret-payload"));

    // 2. Public mode (`include_private = false`): strictly redacts private state & input key names!
    let public = ws
        .explain_causal(SHELL, READ, &act, &rev, None, false, None)
        .unwrap();
    let prs = public
        .cause
        .redraw_summary
        .as_ref()
        .expect("public redraw summary");
    assert_eq!(prs.updates, 5);
    assert_eq!(prs.unchanged_updates, 2);
    assert_eq!(prs.row_refreshes, 1);
    assert_eq!(prs.changed_key_count, 2);
    assert_eq!(prs.last_changed_key_count, 1);
    assert!(prs.state_keys_redacted);
    assert!(prs.changed_state_keys.is_empty());
    assert!(prs.last_changed_state_keys.is_empty());
    assert_eq!(prs.top_invalidating_inputs, vec![
        ("files".to_owned(), 2),
        ("<private>".to_owned(), 1)
    ]);
    let pub_serialized = format!("{:?}", public.data());
    for leak in [
        "secret_token",
        "s3cr3t-val",
        "private_feed",
        "top-secret-payload",
        "secret_clicks",
        "\"extra\"",
    ] {
        assert!(
            !pub_serialized.contains(leak),
            "leaked {leak} in {pub_serialized}"
        );
    }

    // 3. Disabling tracing frees history and drops redraw_summary.
    assert!(ws.trace_view(SHELL, false));
    assert!(ws.slot(SHELL).unwrap().redraw_summary(true).is_none());
}

#[test]
fn large_state_budget_exhaustion_marks_unknown_instead_of_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
            init = function()
                local big = {}
                for i = 1, 5000 do
                    big[i] = i
                end
                return { aaa_big = big, zzz_counter = 0 }
            end,
            update = function(state, msg)
                if msg == "bump" then
                    state.zzz_counter += 1
                end
            end,
            view = function(state)
                return ui.button {
                    tostring(state.zzz_counter),
                    msg = "bump",
                    semantic = { action = "counter.bump", id = "big" },
                }
            end,
        }"#,
    )
    .unwrap();

    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.trace_view(SHELL, true));
    ws.send(SHELL, SHELL, Data::from("bump"));
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    let exp = ws
        .explain_causal(
            SHELL,
            READ,
            &target("counter.bump", "big"),
            &rev,
            None,
            true,
            None,
        )
        .unwrap();
    let rs = exp
        .cause
        .redraw_summary
        .as_ref()
        .expect("redraw summary while traced");
    assert_eq!(rs.updates, 1);
    assert_eq!(
        rs.unchanged_updates, 0,
        "truncated diff must not count as unchanged"
    );
    assert!(rs.state_diff_incomplete, "must report budget exhaustion");
    assert_eq!(rs.unknown_state_updates, 1);
    let data = rs.data();
    assert_eq!(data.get("state_diff_incomplete"), Some(&Data::Bool(true)));
    assert_eq!(data.get("unknown_state_updates"), Some(&Data::Integer(1)));
}
