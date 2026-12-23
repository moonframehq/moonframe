//! On-demand parent/sibling layout geometry extraction from Rune's
//! [`ElementInfo`] list (`Runtime::elements()`).
//!
//! Never runs when inspection and layout tracking are off.

use {
    super::Crumb,
    moonframe_core::{LayoutConstraints, SemanticAction},
    rune::ElementInfo,
    std::collections::HashMap,
};

/// Walk from `start_idx` outward to the same-owner control (`crumb.boundary`)
/// that declares the picked [`SemanticAction`], rather than stopping on a
/// passive child (such as `ui.text`) that merely inherited `picked_action`.
pub(super) fn find_semantic_control(
    elements: &[ElementInfo],
    mut idx: usize,
    crumbs: &HashMap<String, Crumb>,
) -> Option<(usize, String, (String, SemanticAction))> {
    let mut owner: Option<String> = None;
    let mut matched: Option<(usize, String, (String, SemanticAction))> = None;
    loop {
        let el = &elements[idx];
        if let Some(crumb) = el.key.as_deref().and_then(|k| crumbs.get(k)) {
            if let Some(prev) = &owner
                && prev != &crumb.owner
            {
                return matched;
            }
            owner.get_or_insert_with(|| crumb.owner.clone());
            if let Some(action) = crumb.picked_action.as_deref() {
                if let Some((_, _, ref prev_action)) = matched
                    && prev_action != action
                {
                    return matched;
                }
                matched = Some((idx, crumb.owner.clone(), action.clone()));
                if crumb.boundary {
                    return matched;
                }
            } else if matched.is_some() || crumb.boundary {
                return matched;
            }
        }
        idx = el.parent?;
    }
}

fn kind_token(label: &str) -> &str {
    let label = label.strip_prefix("ui.").unwrap_or(label);
    let end = label.find(['.', ' ']).unwrap_or(label.len());
    &label[..end]
}

fn direction_from_label(label: &str) -> Option<&'static str> {
    match kind_token(label) {
        "row" | "hsplit" => Some("row"),
        "column" | "panel" | "list" | "vsplit" => Some("column"),
        _ => None,
    }
}

fn resolve_parent_direction(
    elements: &[ElementInfo],
    parent_idx: usize,
    crumbs: Option<&HashMap<String, Crumb>>,
) -> Option<&'static str> {
    if let Some(crumbs) = crumbs {
        // Walk at most 2 hops up through unkeyed layout wrappers (e.g. Panel body).
        let mut cursor = Some(parent_idx);
        for _ in 0..3 {
            let idx = cursor?;
            let el = &elements[idx];
            if let Some(key) = el.key.as_deref()
                && let Some(crumb) = crumbs.get(key)
                && let Some(dir) = direction_from_label(&crumb.element)
            {
                return Some(dir);
            }
            if el.key.is_some() {
                break;
            }
            cursor = el.parent;
        }
    }
    match elements[parent_idx].role {
        "list" => Some("column"),
        _ => None,
    }
}

/// Extract observed parent bounds, parent direction, sibling count, and
/// sibling main-axis sum for `elements[index]` on demand.
pub(super) fn observe_rune_constraints(
    elements: &[ElementInfo],
    index: usize,
    crumbs: Option<&HashMap<String, Crumb>>,
) -> Option<LayoutConstraints> {
    let parent_idx = elements[index].parent?;
    let parent = elements.get(parent_idx)?;
    let parent_bounds = parent.rect;
    if parent_bounds[2] <= 0.0 && parent_bounds[3] <= 0.0 {
        return None;
    }

    let parent_direction = resolve_parent_direction(elements, parent_idx, crumbs);
    let mut sibling_count = 0usize;
    let mut width_sum = 0.0_f32;
    let mut height_sum = 0.0_f32;

    for (i, el) in elements.iter().enumerate() {
        if i == index || el.parent != Some(parent_idx) {
            continue;
        }
        if el.exiting
            || el.virtual_extent
            || el.key.as_deref() == Some("inspect-layer")
            || matches!(el.role, "dialog" | "popover")
        {
            continue;
        }
        if el.rect[2] <= 0.0 && el.rect[3] <= 0.0 {
            continue;
        }
        sibling_count += 1;
        width_sum += el.rect[2].max(0.0);
        height_sum += el.rect[3].max(0.0);
    }

    let sibling_main_sum = match parent_direction {
        Some("row") => Some(width_sum),
        Some("column") => Some(height_sum),
        _ if sibling_count == 0 => Some(0.0),
        _ => None,
    };

    Some(LayoutConstraints {
        parent_bounds: Some(parent_bounds),
        parent_direction,
        sibling_count: Some(sibling_count),
        sibling_main_sum,
        ..LayoutConstraints::default()
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::{Ui, view},
        moonframe_core::{ActionPermission, ActionScope, Data, SHELL},
        rune::{Env, Runtime},
        std::fs,
    };

    const FRAME: f64 = 1. / 60.;
    const READ: ActionScope<'static> = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };

    fn open_rune(main: &str) -> (tempfile::TempDir, Runtime<Ui>) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.luau"), main).unwrap();
        let mut window = Runtime::new(
            Ui::open(dir.path().to_owned(), None),
            view,
            (600., 300.),
            Env::new(true, 1.),
        );
        window.poll = Some(crate::poll);
        for _ in 0..10 {
            window.frame(FRAME);
        }
        (dir, window)
    }

    #[test]
    fn rune_layout_constraints_explains_max_width_and_parent_bound_clamps() {
        let (_dir, mut window) = open_rune(
            r#"return mod {
                init = function() return { count = 0 } end,
                update = function(state, msg)
                    if msg == "bump" then state.count += 1 end
                end,
                view = function(state)
                    return ui.row {
                        width = 600,
                        height = 120,
                        padding = "large",
                        gap = "normal",
                        ui.row {
                            width = 100,
                            height = 60,
                            ui.text "Sidebar",
                        },
                        ui.row {
                            grow = true,
                            max_width = 342,
                            height = 60,
                            msg = "bump",
                            semantic = { action = "panel.open", id = "clamped-panel" },
                            ui.text { "Clamped " .. tostring(state.count) },
                        },
                    }
                end,
            }"#,
        );

        // Inspection off: zero crumbs and no layout tracking cost.
        assert!(window.state.crumbs.borrow().is_empty());
        assert!(Ui::causal_at(&window, 200., 40., READ, None, true).is_none());

        // Enable tracing + layout tracking, perform 2 state-changing and 1 no-op updates.
        window.update(|ui, _| {
            assert!(ui.workspace_mut().trace_view(SHELL, true));
            ui.workspace_mut().send(SHELL, SHELL, Data::from("bump"));
            ui.workspace_mut().send(SHELL, SHELL, Data::from("noop"));
            ui.workspace_mut().send(SHELL, SHELL, Data::from("bump"));
            ui.inspect_for(SHELL);
        });
        for _ in 0..8 {
            window.frame(FRAME);
        }

        let (x, y) = {
            let elements = window.elements();
            let el = elements
                .iter()
                .find(|e| e.text.as_deref() == Some("Clamped 2") && !e.exiting)
                .expect("clamped panel label drawn");
            (el.visible[0] + 10., el.visible[1] + el.visible[3] * 0.5)
        };

        let exp = Ui::causal_at(&window, x, y, READ, None, true)
            .expect("causal hit")
            .expect("current revision");
        let obs = exp.layout.as_ref().expect("layout observation");
        assert!(
            (obs.bounds[2] - 342.).abs() < 1.5,
            "bounds: {:?}",
            obs.bounds
        );

        let c = obs.constraints.as_ref().expect("layout constraints");
        assert_eq!(c.parent_direction, Some("row"));
        assert_eq!(c.parent_padding, Some([16., 16., 16., 16.]));
        assert_eq!(c.parent_gap, Some(8.));
        assert_eq!(c.sibling_count, Some(1));
        assert!(
            c.sibling_main_sum.is_some_and(|s| (s - 100.).abs() < 1.5),
            "{c:?}"
        );
        assert!(
            c.parent_available
                .is_some_and(|[aw, _]| (aw - 568.).abs() < 1.5),
            "{c:?}"
        );
        assert_eq!(c.max_width, Some(342.));
        assert_eq!(c.flex, Some(1.0));
        assert_eq!(c.clamped_by, Some("max_width"), "{c:?}");
        assert!(!exp.unknown.iter().any(|u| u == "layout_constraints"));

        // Redraw summary captures both state-changing updates and the unchanged update.
        let redraw = exp
            .cause
            .redraw_summary
            .as_ref()
            .expect("redraw summary while traced");
        assert_eq!(redraw.updates, 3);
        assert_eq!(redraw.unchanged_updates, 1);
        assert_eq!(redraw.changed_key_count, 1);
        assert_eq!(redraw.last_changed_state_keys, vec!["count"]);
        assert!(!redraw.state_keys_redacted);
    }

    #[test]
    fn rune_layout_constraints_detects_parent_bound_on_growing_panel() {
        let (_dir, mut window) = open_rune(
            r#"return mod {
                view = function()
                    return ui.row {
                        width = 400,
                        height = 100,
                        padding = "large",
                        gap = "normal",
                        ui.row {
                            width = 100,
                            height = 40,
                            ui.text "Left",
                        },
                        ui.row {
                            grow = true,
                            height = 40,
                            msg = "pick",
                            semantic = { action = "panel.open", id = "fill-panel" },
                            ui.text "Fills remaining 260 px",
                        },
                    }
                end,
            }"#,
        );

        window.update(|ui, _| ui.inspect_for(SHELL));
        for _ in 0..8 {
            window.frame(FRAME);
        }

        let (x, y) = {
            let elements = window.elements();
            let el = elements
                .iter()
                .find(|e| e.text.as_deref() == Some("Fills remaining 260 px") && !e.exiting)
                .expect("panel label");
            (el.visible[0] + 10., el.visible[1] + el.visible[3] * 0.5)
        };

        let exp = Ui::causal_at(&window, x, y, READ, None, false)
            .expect("causal hit")
            .expect("current revision");
        let obs = exp.layout.as_ref().expect("layout observation");
        // 400 - 32 (padding) - 100 (sibling) - 8 (gap) = 260 px
        assert!(
            (obs.bounds[2] - 260.).abs() < 1.5,
            "bounds: {:?}",
            obs.bounds
        );
        let c = obs.constraints.as_ref().expect("constraints");
        assert_eq!(c.parent_direction, Some("row"));
        assert_eq!(c.sibling_count, Some(1));
        assert_eq!(c.flex, Some(1.0));
        assert_eq!(c.clamped_by, Some("parent_bound"), "{c:?}");
        assert!(!exp.unknown.iter().any(|u| u == "layout_constraints"));
    }

    #[test]
    fn inspector_preview_shows_both_decisions_and_sleeps_when_idle() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            include_str!("../../../../examples/property-inspector/main.luau"),
        )
        .unwrap();
        let ui = Ui::open(dir.path().to_owned(), None);
        let data = serde_json::json!({
            "screen":7, "sheet":{
                "owner":"card","action":"card.open","id":"heading",
                "measured":{"renderer":"rune","bounds":[10,30,120,40],"visible":[10,30,120,40]},
                "declared":{"kind":"row","grow":false,"label_weight":"normal","padding":"small"}
            },
            "preview":{"property":"padding","detail":"Small → Large",
                "sample":{"label_weight":"normal","padding":"large"}}
        });
        ui.workspace_mut()
            .set_host("reviewer", moonframe_providers::from_json(&data).unwrap());
        let mut window = Runtime::new(ui, view, (640., 720.), Env::new(true, 1.));
        window.poll = Some(crate::poll);
        for _ in 0..30 {
            window.frame(FRAME);
        }
        let elements = window.elements();
        for title in [
            "Measured hit · rune",
            "Current",
            "Checked",
            "Reject",
            "Approve change",
        ] {
            assert!(
                elements.iter().any(|el| el.text.as_deref() == Some(title)
                    && el.visible == el.rect
                    && el.opacity > 0.
                    && el.rect[2] > 0.),
                "missing {title}"
            );
        }
        let commits = window.stats.commits;
        let builds = window.state.workspace().views_run();
        for _ in 0..8 {
            assert!(!window.update_if(|ui, tx| crate::poll(ui, 0.125, tx)));
            window.frame(FRAME);
        }
        assert_eq!(window.stats.commits, commits);
        assert_eq!(window.state.workspace().views_run(), builds);
        assert_eq!(window.wake_deadline(), None);
    }

    #[test]
    fn rune_interactive_pick_forwards_target_and_bounds_to_active_agent() {
        let (_dir, mut window) = open_rune(
            r#"return mod {
                view = function()
                    return ui.column {
                        width = 400,
                        height = 120,
                        ui.row {
                            width = 200,
                            height = 28,
                            msg = "first",
                            semantic = { action = "row.pick", id = "first" },
                            ui.text "First",
                        },
                        ui.row {
                            width = 200,
                            height = 28,
                            padding = "small",
                            msg = "second",
                            semantic = { action = "row.pick", id = "second" },
                            ui.text { weight = "normal", "Second" },
                        },
                    }
                end,
            }"#,
        );

        let (mut agent, bridge) = crate::launch::agent::connect_in_process_for_test();
        let (tx, rx) = std::sync::mpsc::channel();
        window.update(|ui, _| {
            agent.install(
                &mut ui.workspace_mut(),
                std::sync::Arc::new(move || {
                    let _ = tx.send(());
                }),
            );
            ui.window_agent = Some(agent);
            ui.inspect_for(SHELL);
        });
        for _ in 0..6 {
            window.frame(FRAME);
        }

        let (x, y) = {
            let elements = window.elements();
            let el = elements
                .iter()
                .find(|e| e.text.as_deref() == Some("Second") && !e.exiting)
                .expect("second button drawn");
            (el.visible[0] + 6., el.visible[1] + el.visible[3] * 0.5)
        };
        window.pointer_down(x, y);
        window.pointer_up(x, y);
        for _ in 0..12 {
            window.frame(FRAME);
        }

        let b = std::sync::Arc::clone(&bridge);
        let (res_tx, res_rx) = std::sync::mpsc::channel();
        let handle = std::thread::spawn(move || {
            let picked_reply = b.handle_wire(&serde_json::json!({"method": "picked"}));
            let rev = b.handle_wire(&serde_json::json!({"method": "status"}))["revision"]
                .as_str()
                .unwrap()
                .to_owned();
            let explain = b.handle_wire(&serde_json::json!({
                "method": "explain",
                "owner": "shell",
                "action": "row.pick",
                "id": "second",
                "revision": rev,
            }));
            let sheet = b.handle_review_command(&serde_json::json!({"review":"properties"}));
            let _ = res_tx.send((picked_reply, explain, sheet));
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let (picked_reply, explain, sheet) = loop {
            while rx.try_recv().is_ok() {
                window.update(|ui, _| {
                    if let Some(mut agent) = ui.window_agent.take() {
                        let _ = agent.drain_live(&mut ui.workspace_mut());
                        ui.window_agent = Some(agent);
                    }
                });
            }
            if let Ok(pair) = res_rx.try_recv() {
                let _ = handle.join();
                break pair;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "agent worker timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let last_obs = window.state.take_last_pick_observation();
        assert!(
            last_obs.is_some(),
            "expected Rune interactive pick observation"
        );
        assert!(crate::launch::agent::has_pick_for_test());
        window.update(|ui, _| {
            ui.inspect_for(SHELL);
            ui.answer_pick(None);
        });
        assert!(!crate::launch::agent::has_pick_for_test());
        crate::launch::agent::clear_pick_for_test();

        assert_eq!(
            picked_reply["item"]["id"], "second",
            "{picked_reply} last_obs={last_obs:?}"
        );
        assert!(
            explain["observed"]["allocated_bounds"].is_object(),
            "expected forwarded Rune bounds in explain: {explain}"
        );
        assert_eq!(explain["observed"]["allocated_bounds"]["renderer"], "rune");
        assert_eq!(sheet["measured"]["renderer"], "rune", "{sheet}");
        assert_eq!(sheet["declared"]["padding"], "small", "{sheet}");
        assert_eq!(sheet["declared"]["label_weight"], "normal");
        assert_eq!(sheet["choices"], serde_json::json!([]));
    }
}
