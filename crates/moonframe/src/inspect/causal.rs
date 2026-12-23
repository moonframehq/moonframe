//! On-demand causal introspection for GPUI picks.
//!
//! Assembles [`moonframe_core::LayoutObservation`] (actual allocated bounds,
//! clipped visible rect, clipped edges, later-painted non-descendant occlusion,
//! and descendant label clipping) directly from the frame's recorded
//! [`Placed`] list and binds it to the picked instance and draw revision.
//!
//! Zero cost when inspection is off: [`Inspector::recording`] is false and no
//! [`Tracked`] nodes or [`Placed`] records are created.

#[path = "constraints.rs"]
mod constraints;

use {
    crate::inspect::{Crumb, FocusKind, Inspector, Pickable, Placed, aim, source_of},
    gpui_kit::*,
    moonframe_core::{
        ActionError, ActionScope, CaptureError, CaptureGrant, CausalExplanation, LayoutObservation,
        PickReport, Workspace, detect_clip, rect_contains_point, rects_overlap,
    },
    std::rc::Rc,
};

fn rect_of(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

fn is_descendant(candidate: &Placed, ancestor: &Rc<Crumb>) -> bool {
    let mut current = candidate.crumb.parent.as_ref();
    while let Some(crumb) = current {
        if Rc::ptr_eq(crumb, ancestor) {
            return true;
        }
        current = crumb.parent.as_ref();
    }
    false
}

fn is_text_label(placed: &Placed) -> bool {
    matches!(placed.crumb.block, Some(Pickable::Text(_)))
        || placed.crumb.label.starts_with("text.")
        || placed.crumb.label.starts_with("text ")
        || placed.crumb.label == "text"
}

/// Observe actual layout allocation, clip rect, occlusion and descendant label
/// clipping for `recorded[index]` in one GPUI frame.
pub(crate) fn observe_placed_at(
    recorded: &[Placed],
    index: usize,
    pick_point: Option<Point<Pixels>>,
) -> LayoutObservation {
    let placed = &recorded[index];
    let bounds = rect_of(placed.bounds);
    let visible = rect_of(placed.visible);
    let mut obs = LayoutObservation::from_rects("gpui", bounds, visible);
    let pt = pick_point.map(|p| [f32::from(p.x), f32::from(p.y)]);
    obs.pick_point = pt;
    obs.focused = disambiguate_focus(recorded, placed);
    obs.constraints = constraints::observe_placed_constraints(recorded, index);

    let mut saw_label = false;
    let mut any_label_clipped = false;
    let mut point_occluded = false;

    for later in &recorded[index + 1..] {
        if is_descendant(later, &placed.crumb) {
            if is_text_label(later) {
                saw_label = true;
                let (clipped, _) = detect_clip(rect_of(later.bounds), rect_of(later.visible));
                any_label_clipped |= clipped;
            }
            continue;
        }
        let later_visible = rect_of(later.visible);
        if later_visible[2] <= 0.0 || later_visible[3] <= 0.0 {
            continue;
        }
        if let Some(point) = pt
            && rect_contains_point(later_visible, point)
        {
            obs.occluded = true;
            obs.occluded_by = Some(later.crumb.label.clone());
            point_occluded = true;
        } else if !point_occluded && rects_overlap(visible, later_visible) {
            obs.occluded = true;
            if obs.occluded_by.is_none() {
                obs.occluded_by = Some(later.crumb.label.clone());
            }
        }
    }

    if is_text_label(placed) {
        obs.label_clipped = Some(obs.clipped);
    } else if saw_label {
        obs.label_clipped = Some(any_label_clipped);
    }

    obs
}

fn disambiguate_focus(recorded: &[Placed], placed: &Placed) -> Option<bool> {
    let focused = placed.focused?;
    if focused && matches!(placed.crumb.focus, FocusKind::Input { .. }) {
        let matched = recorded
            .iter()
            .filter(|item| {
                item.focused == Some(true) && matches!(item.crumb.focus, FocusKind::Input { .. })
            })
            .count();
        if matched > 1 {
            return None;
        }
    }
    Some(focused)
}

fn find_placed_index(recorded: &[Placed], placed: &Placed) -> Option<usize> {
    recorded
        .iter()
        .rposition(|item| Rc::ptr_eq(&item.crumb, &placed.crumb))
        .or_else(|| recorded.iter().rposition(|item| item.path == placed.path))
}

fn owner_of(crumb: &Rc<Crumb>) -> String {
    crumb
        .trail()
        .iter()
        .rev()
        .find_map(|c| c.owner.as_deref())
        .unwrap_or(moonframe_core::SHELL)
        .to_owned()
}

impl Inspector {
    /// On-demand focus synchronization for recorded [`Placed`] nodes in a live
    /// GPUI window (used when `MoonframeApp` is nested inside `MainWindow`).
    /// Never runs when inspection is off.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Used by causal inspection queries and tests")
    )]
    pub(crate) fn sync_focus(&self, inputs: &crate::input::Inputs, window: &Window, cx: &App) {
        if !self.recording() {
            return;
        }
        let window_focused = window.focused(cx).is_some();
        let focused_input = window_focused.then(|| inputs.focused(window, cx)).flatten();
        let any_input_focused = focused_input.is_some();
        for placed in self.sink.borrow_mut().iter_mut() {
            if !window_focused {
                placed.focused = Some(false);
                continue;
            }
            match &placed.crumb.focus {
                FocusKind::None => placed.focused = Some(false),
                FocusKind::Input {
                    owner,
                    to,
                    change,
                    submit,
                    blur,
                } => {
                    placed.focused = Some(focused_input.as_ref().is_some_and(|(wiring, _)| {
                        wiring.owner == *owner
                            && wiring.to == *to
                            && wiring.change == *change
                            && wiring.submit == *submit
                            && wiring.blur == *blur
                    }));
                },
                FocusKind::Other => {
                    placed.focused = if any_input_focused {
                        Some(false)
                    } else {
                        None
                    };
                },
            }
        }
    }

    /// Observe layout allocation, clipping and occlusion for `placed` within
    /// the last recorded GPUI frame.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Used by causal inspection queries and tests")
    )]
    pub(crate) fn observe_placed(
        &self,
        placed: &Placed,
        pick_point: Option<Point<Pixels>>,
    ) -> LayoutObservation {
        let recorded = self.sink.borrow();
        if let Some(index) = find_placed_index(&recorded, placed) {
            observe_placed_at(&recorded, index, pick_point)
        } else {
            let mut obs = LayoutObservation::from_rects(
                "gpui",
                rect_of(placed.bounds),
                rect_of(placed.visible),
            );
            obs.pick_point = pick_point.map(|p| [f32::from(p.x), f32::from(p.y)]);
            obs.focused = placed.focused;
            obs
        }
    }

    /// Resolve the deepest visible semantic control under `point` and assemble
    /// its revision-bound causal explanation (allocated bounds, clipping,
    /// occlusion, winning style provenance, and draw cause ancestry).
    ///
    /// Returns `None` when inspection/layout tracking is off or no semantic
    /// control lies under `point`.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Used by causal inspection queries and tests")
    )]
    pub(crate) fn explain_at(
        &self,
        ws: &Workspace,
        point: Point<Pixels>,
        scope: ActionScope<'_>,
        permitted_input: Option<&str>,
        include_private: bool,
    ) -> Option<Result<CausalExplanation, ActionError>> {
        if !self.recording() {
            return None;
        }
        let recorded = self.sink.borrow();
        let chain = aim::lineage(&recorded, point);
        let start = chain
            .iter()
            .position(|placed| placed.crumb.picked_action.is_some())?;
        let action_rc = chain[start].crumb.picked_action.as_ref()?;
        let mut picked = &chain[start];
        for candidate in &chain[start + 1..] {
            if candidate
                .crumb
                .picked_action
                .as_ref()
                .is_some_and(|other| Rc::ptr_eq(other, action_rc))
            {
                picked = candidate;
            } else {
                break;
            }
        }
        let (revision, target) = picked.crumb.picked_action.as_deref()?;
        let owner = owner_of(&picked.crumb);
        let index = find_placed_index(&recorded, picked)?;
        let obs = observe_placed_at(&recorded, index, Some(point));
        Some(ws.explain_causal(
            &owner,
            scope,
            target,
            revision,
            permitted_input,
            include_private,
            Some(&obs),
        ))
    }

    /// Resolve a private layout hit under `point` (even when clipped or
    /// partially occluded) and return its revision-bound causal explanation.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Used by causal inspection queries and tests")
    )]
    pub(crate) fn explain_layout_at(
        &self,
        ws: &Workspace,
        point: Point<Pixels>,
        grant: CaptureGrant<'_>,
        include_private: bool,
    ) -> Option<Result<CausalExplanation, CaptureError>> {
        if !self.recording() {
            return None;
        }
        let recorded = self.sink.borrow();
        let chain = aim::lineage(&recorded, point);
        let picked = chain.iter().find(|placed| placed.crumb.layout.is_some())?;
        let hit = picked.crumb.layout.as_deref()?;
        let index = find_placed_index(&recorded, picked)?;
        let obs = observe_placed_at(&recorded, index, Some(point));
        Some(ws.explain_causal_hit(hit, grant, include_private, Some(&obs)))
    }

    /// Build a causal pick report for `placed` using the last recorded GPUI
    /// frame's bounds, clipping and occlusion observations.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Used by causal inspection queries and tests")
    )]
    pub(crate) fn report_causal(
        &self,
        placed: &Placed,
        ws: &Workspace,
        asker: Option<&str>,
        pick_point: Option<Point<Pixels>>,
    ) -> String {
        let trail = placed.crumb.trail();
        let (owner, source, line) = source_of(placed, ws);
        let at = match (source.as_deref(), line) {
            (Some(src), Some(line)) => format!("{}:{line}", src.display()),
            (Some(src), None) => src.display().to_string(),
            (None, _) => "an unknown file".to_owned(),
        };
        let inside = crate::inspect::labels_for(&trail, ws, asker);
        let bounds = rect_of(placed.bounds);
        let obs = self.observe_placed(placed, pick_point);
        ws.pick_report_causal(
            &PickReport {
                element: &placed.crumb.label,
                owner: &owner,
                at: &at,
                inside: &inside,
                drawn: Some(bounds),
                sends: placed.crumb.sends.as_ref(),
                copy_to: None,
            },
            asker,
            placed.crumb.picked_action.as_deref(),
            Some(&obs),
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::inspect::{Crumb, FocusKind, Inspector, Pickable, Placed},
        gpui_kit::{Bounds, Corners, TestAppContext, point, px, size},
        moonframe_core::{
            ActionError, ActionPermission, ActionScope, CaptureGrant, Data, SHELL, Workspace,
        },
        std::{fs, rc::Rc},
    };

    const READ: ActionScope<'static> = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };

    fn make_placed(
        label: &str,
        path: &str,
        parent: Option<&Placed>,
        bounds: (f32, f32, f32, f32),
        visible: (f32, f32, f32, f32),
        picked_action: Option<Rc<(String, moonframe_core::SemanticAction)>>,
        layout: Option<Rc<moonframe_core::LayoutHit>>,
    ) -> Placed {
        let crumb = Rc::new(Crumb {
            label: label.to_owned(),
            line: Some(1),
            owner: None,
            path: Some(path.to_owned()),
            parent: parent.map(|p| p.crumb.clone()),
            sends: None,
            block: label
                .starts_with("text")
                .then(|| Pickable::Text("label".to_owned())),
            layout,
            picked_action,
            focus: FocusKind::None,
        });
        Placed {
            bounds: Bounds::new(
                point(px(bounds.0), px(bounds.1)),
                size(px(bounds.2), px(bounds.3)),
            ),
            visible: Bounds::new(
                point(px(visible.0), px(visible.1)),
                size(px(visible.2), px(visible.3)),
            ),
            corners: Corners::default(),
            path: path.to_owned(),
            crumb,
            focused: None,
        }
    }

    #[test]
    fn gpui_causal_explains_clipping_occlusion_style_and_cause_bound_to_revision() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("style.luau"),
            r#"return style {
                rules = {
                    [".tree-row:selected"] = { background = "accent/20", color = "accent" },
                },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                init = function() return { active = true } end,
                update = function(state, msg)
                    if msg == "toggle" then state.active = not state.active end
                end,
                view = function(state)
                    return ui.row {
                        class = "tree-row",
                        selected = state.active,
                        msg = "toggle",
                        semantic = { action = "row.pick", id = "item-1" },
                        ui.text { "Very long label", weight = "bold" },
                    }
                end,
            }"#,
        )
        .unwrap();

        let mut ws = Workspace::open(dir.path(), false);
        assert!(ws.trace_view(SHELL, true));
        ws.send(SHELL, SHELL, Data::from("toggle"));
        ws.send(SHELL, SHELL, Data::from("toggle"));

        let root_node = ws.slot(SHELL).unwrap().view().unwrap();
        let action = Rc::new(ws.inspector_action(SHELL, root_node).unwrap());

        // Inspection off -> explain_at returns None immediately.
        let mut inspector = Inspector::default();
        assert!(
            inspector
                .explain_at(&ws, point(px(20.), px(10.)), READ, None, true)
                .is_none()
        );

        // Enable layout tracking and populate a frame with:
        // - row partially clipped on the right (allocated 200px, visible 120px)
        // - child text clipped on the right
        // - later-painted non-descendant overlay partially overlapping row
        inspector.track_layout(true);
        let row = make_placed(
            "row.tree-row",
            "shell",
            None,
            (0., 0., 200., 24.),
            (0., 0., 120., 24.),
            Some(action.clone()),
            None,
        );
        let label = make_placed(
            "text \"Very long label\"",
            "shell/0",
            Some(&row),
            (8., 4., 160., 16.),
            (8., 4., 112., 16.),
            Some(action.clone()),
            None,
        );
        let overlay = make_placed(
            "overlay.toast",
            "shell/overlay",
            None,
            (90., 0., 60., 24.),
            (90., 0., 60., 24.),
            None,
            None,
        );
        *inspector.sink().unwrap().borrow_mut() = vec![row.clone(), label, overlay];

        let explanation = inspector
            .explain_at(&ws, point(px(20.), px(10.)), READ, None, true)
            .unwrap()
            .unwrap();
        let layout = explanation.layout.as_ref().unwrap();
        assert_eq!(layout.renderer, "gpui");
        assert!(layout.clipped);
        assert_eq!(layout.clipped_edges, vec!["right"]);
        assert_eq!(layout.label_clipped, Some(true));
        assert!(layout.occluded);
        assert_eq!(layout.occluded_by.as_deref(), Some("overlay.toast"));

        // Winning style resolved from stylesheet `.tree-row:selected`.
        assert!(
            explanation
                .style
                .winners
                .iter()
                .any(|w| w.property == "background" && w.origin.selector == ".tree-row:selected")
        );
        assert!(
            explanation
                .style
                .winners
                .iter()
                .any(|w| w.property == "color" && w.origin.selector == ".tree-row:selected")
        );

        // Cause & update ancestry bound to draw revision.
        assert_eq!(explanation.cause.draw_cause_kind, Some("update"));
        assert!(explanation.cause.history_recorded);
        assert!(
            explanation
                .cause
                .ancestry
                .iter()
                .any(|s| s.kind == "update")
        );

        // Strict honesty: allocated_bounds and winning_style resolved; presentation & focus_state remain unknown.
        assert!(!explanation.unknown.iter().any(|u| u == "winning_style"));
        assert!(!explanation.unknown.iter().any(|u| u == "allocated_bounds"));
        assert!(explanation.unknown.iter().any(|u| u == "presentation"));
        assert!(explanation.unknown.iter().any(|u| u == "focus_state"));

        // Report contains layout, winning style, revision and unknowns.
        let report = inspector.report_causal(&row, &ws, None, Some(point(px(20.), px(10.))));
        assert!(report.contains("clipped: right"), "{report}");
        assert!(report.contains("label clipped"), "{report}");
        assert!(report.contains(".tree-row:selected"), "{report}");
        assert!(report.contains("presentation"), "{report}");

        // After a state update advances the revision, the recorded pick is rejected as Stale!
        ws.send(SHELL, SHELL, Data::from("toggle"));
        let stale = inspector
            .explain_at(&ws, point(px(20.), px(10.)), READ, None, true)
            .unwrap();
        assert_eq!(stale, Err(ActionError::Stale));
    }

    #[test]
    fn a_pick_for_a_plugin_names_nothing_of_the_views_around_it() {
        let dir = tempfile::tempdir().unwrap();
        let (shell, plugin) = (dir.path().join("shell"), dir.path().join("spy"));
        for folder in [&shell, &plugin] {
            fs::create_dir_all(folder).unwrap();
            fs::write(
                folder.join("main.luau"),
                "return mod { view = function() return ui.text 'here' end }",
            )
            .unwrap();
        }
        let mods = plugin.join("mods/spy");
        fs::create_dir_all(&mods).unwrap();
        fs::rename(plugin.join("main.luau"), mods.join("main.luau")).unwrap();
        let roots =
            moonframe_core::Roots::profile(shell, [plugin], None, None, dir.path().join("user"));
        let mut ws = Workspace::open(roots, false);
        // An app with chats keeps them from plugins.
        ws.set_host("chat", Data::map([("available", true.into())]));
        assert!(ws.slot("spy").is_some());

        let whole = (0., 0., 10., 10.);
        let place = |label: &str, owner: Option<&str>, parent: Option<&Placed>| {
            let mut placed = make_placed(label, label, parent, whole, whole, None, None);
            Rc::get_mut(&mut placed.crumb).unwrap().owner = owner.map(str::to_owned);
            placed
        };
        let around = place("text \"swordfish\"", None, None);
        let root = place("mod spy", Some("spy"), Some(&around));
        let own = place("text \"mine\"", None, Some(&root));

        let theirs = crate::inspect::report_for(&own, &ws, Some("spy"));
        assert!(!theirs.contains("swordfish"), "{theirs}");
        assert!(theirs.contains("mod spy"), "{theirs}");
        let causal = Inspector::default().report_causal(&own, &ws, Some("spy"), None);
        assert!(!causal.contains("swordfish"), "{causal}");
        // The user's own pick says where it is in the window.
        let users = crate::inspect::report(&own, &ws);
        assert!(users.contains("swordfish"), "{users}");
    }

    #[test]
    fn gpui_explain_layout_at_handles_private_clipped_rows() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"local MIN = 240
return mod {
    styles = {
        [".chat-row"] = { padding = 8 },
    },
    view = function()
        return ui.row {
            class = "chat-row",
            layout = ui.width_decision {
                feature = "timestamp", public = true, prop = 220,
                constant = "MIN", minimum = MIN,
            },
            ui.text "Alice",
        }
    end,
}"#,
        )
        .unwrap();
        let ws = Workspace::open(dir.path(), false);
        let root_node = ws.slot(SHELL).unwrap().view().unwrap();
        let hit = Rc::new(moonframe_core::LayoutHit::record(&ws, SHELL, root_node).unwrap());

        let mut inspector = Inspector::default();
        inspector.track_layout(true);
        let row = make_placed(
            "row.chat-row",
            "shell",
            None,
            (0., 0., 220., 32.),
            (0., 0., 180., 32.),
            None,
            Some(hit),
        );
        *inspector.sink().unwrap().borrow_mut() = vec![row];

        let grant = CaptureGrant {
            owner: SHELL,
            inputs: &[],
        };
        let explanation = inspector
            .explain_layout_at(&ws, point(px(10.), px(10.)), grant, true)
            .unwrap()
            .unwrap();
        assert!(explanation.layout.as_ref().unwrap().clipped);
        assert!(
            explanation
                .style
                .winners
                .iter()
                .any(|w| w.property == "padding" && w.origin.selector == ".chat-row")
        );
        assert!(explanation.unknown.iter().any(|u| u == "presentation"));
    }

    #[gpui_kit::test]
    fn gpui_placed_resolves_focus_state_on_live_window_inputs_and_rows(cx: &mut TestAppContext) {
        use {
            crate::{
                app::{Hub, Launch, MoonframeApp},
                backends::Backends,
                hosted::Registry,
            },
            gpui_kit::{AppContext as _, Entity, component::Root},
            moonframe_packages::paths::Folders,
            moonframe_providers::Natives,
            std::{cell::RefCell, sync::Arc},
        };
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::actions::bind_keys(cx);
        });
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("style.luau"),
            r#"return style {
                rules = {
                    ["input:focus"] = { border_color = "accent" },
                    [".row-item"] = { background = "card" },
                },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                init = function() return { text = "" } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.edit then state.text = msg.value end
                end,
                view = function(state)
                    return ui.column {
                        ui.input {
                            id = "search",
                            value = state.text,
                            change = { edit = true },
                            placeholder = "Search",
                        },
                        ui.row {
                            class = "row-item",
                            msg = "noop",
                            semantic = { action = "row.pick", id = "r1" },
                            ui.text "First row",
                        },
                    }
                end,
            }"#,
        )
        .unwrap();

        let ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let chrome = ws.chrome();
        let folders = Folders {
            builtin: dir.path().to_owned(),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let backends = Arc::new(Backends::for_app("inspect-causal"));
        let views = Registry::default();
        cx.update(|cx| {
            Hub::install(
                &ws,
                Natives::default(),
                Launch {
                    view_diagnostics: None,
                    entries: Default::default(),
                    providers: Default::default(),
                    folders: folders.clone(),
                    backends: backends.clone(),
                    views: views.clone(),
                    chrome,
                    windows: Default::default(),
                },
                cx,
            );
        });
        let app_slot: Rc<RefCell<Option<Entity<MoonframeApp>>>> = Default::default();
        let slot_for_build = app_slot.clone();
        let (_, visual) = cx.add_window_view(move |window, cx| {
            let app =
                cx.new(|cx| MoonframeApp::new(ws, chrome, folders, backends, views, window, cx));
            *slot_for_build.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        visual.run_until_parked();
        let app = app_slot.borrow().clone().unwrap();

        // Turn on layout tracking and draw one unfocused frame.
        app.update(visual, |app, cx| {
            app.inspector.track_layout(true);
            cx.notify();
        });
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        // Nothing focused in window -> both input and row resolve focused = Some(false)
        // and `focus_state` is removed from `unknown`!
        let (input_point, row_point) = app.read_with(visual, |app, _| {
            let recorded = app.inspector.recorded();
            let items = recorded.borrow();
            let input = items
                .iter()
                .find(|p| p.crumb.label.starts_with("input"))
                .expect("tracked input");
            let row = items
                .iter()
                .find(|p| p.crumb.label.contains("row-item"))
                .expect("tracked row");
            assert_eq!(input.focused, Some(false));
            assert_eq!(row.focused, Some(false));
            let row_exp = app
                .inspector
                .explain_at(&app.workspace, row.visible.center(), READ, None, true)
                .unwrap()
                .unwrap();
            assert_eq!(row_exp.layout.as_ref().unwrap().focused, Some(false));
            assert!(!row_exp.unknown.iter().any(|u| u == "focus_state"));
            (input.visible.center(), row.visible.center())
        });

        // Click the input to focus it and redraw.
        visual.simulate_mouse_down(input_point, gpui_kit::MouseButton::Left, Default::default());
        visual.simulate_mouse_up(input_point, gpui_kit::MouseButton::Left, Default::default());
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
            // Also verify `sync_focus` restores focus when `Placed::focused` is absent
            // (e.g. when `MoonframeApp` is nested inside `MainWindow`).
            let app_ref = app.read(cx);
            for placed in app_ref.inspector.recorded().borrow_mut().iter_mut() {
                placed.focused = None;
            }
            app_ref.inspector.sync_focus(&app_ref.inputs, window, cx);
        });

        // Now the input has focused == Some(true), `input:focus` wins `border_color`,
        // and the row stays focused == Some(false) — both resolve `focus_state`!
        app.read_with(visual, |app, _| {
            let recorded = app.inspector.recorded();
            let items = recorded.borrow();
            let input = items
                .iter()
                .find(|p| p.crumb.label.starts_with("input"))
                .expect("focused input");
            assert_eq!(input.focused, Some(true));
            let obs = app.inspector.observe_placed(input, Some(input_point));
            assert_eq!(obs.focused, Some(true));

            let rev = app.workspace.view_actions(SHELL, READ).unwrap().revision;
            let root = app.workspace.slot(SHELL).unwrap().view().unwrap();
            let moonframe_core::Node::Stack(col) = root else {
                panic!("expected root column");
            };
            let input_node = &col.children[0];
            let exp = app
                .workspace
                .explain_causal_node(SHELL, &rev, input_node, &[root], true, Some(&obs))
                .unwrap();
            assert!(!exp.unknown.iter().any(|u| u == "focus_state"));
            assert!(
                exp.style
                    .winners
                    .iter()
                    .any(|w| w.property == "border_color" && w.origin.selector == "input:focus"),
                "{:?}",
                exp.style.winners
            );

            let row_exp = app
                .inspector
                .explain_at(&app.workspace, row_point, READ, None, true)
                .unwrap()
                .unwrap();
            assert_eq!(row_exp.layout.as_ref().unwrap().focused, Some(false));
            assert!(!row_exp.unknown.iter().any(|u| u == "focus_state"));
        });
    }
}
