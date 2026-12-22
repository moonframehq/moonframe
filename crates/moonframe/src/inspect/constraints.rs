//! On-demand parent/sibling layout geometry extraction from GPUI's recorded
//! [`Placed`] list.
//!
//! Never runs when inspection is off (`Inspector::recording() == false`).

use {crate::inspect::Placed, moonframe_core::LayoutConstraints, std::rc::Rc};

fn rect_of(bounds: gpui_kit::Bounds<gpui_kit::Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

fn kind_token(label: &str) -> &str {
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

fn is_floating_label(label: &str) -> bool {
    matches!(kind_token(label), "overlay" | "popover")
}

/// Find the nearest recorded ancestor index in `recorded[..index]`, skipping
/// unrecorded crumbs (such as `mod <name>` markers whose `path` is `None`).
fn nearest_recorded_parent(recorded: &[Placed], index: usize) -> Option<usize> {
    let before = &recorded[..index];
    let mut current = recorded[index].crumb.parent.as_ref();
    while let Some(crumb) = current {
        if let Some(found) = before
            .iter()
            .rposition(|item| Rc::ptr_eq(&item.crumb, crumb))
        {
            return Some(found);
        }
        if let Some(path) = &crumb.path
            && let Some(found) = before.iter().rposition(|item| &item.path == path)
        {
            return Some(found);
        }
        current = crumb.parent.as_ref();
    }
    None
}

/// Extract observed parent bounds, parent direction, sibling count, and
/// sibling main-axis sum for `recorded[index]` on demand.
pub(super) fn observe_placed_constraints(
    recorded: &[Placed],
    index: usize,
) -> Option<LayoutConstraints> {
    let parent_idx = nearest_recorded_parent(recorded, index)?;
    let parent = &recorded[parent_idx];
    let parent_bounds = rect_of(parent.bounds);
    if parent_bounds[2] <= 0.0 && parent_bounds[3] <= 0.0 {
        return None;
    }

    let parent_direction = direction_from_label(&parent.crumb.label);
    let mut sibling_count = 0usize;
    let mut width_sum = 0.0_f32;
    let mut height_sum = 0.0_f32;

    for (i, item) in recorded.iter().enumerate().skip(parent_idx + 1) {
        if i == index || is_floating_label(&item.crumb.label) {
            continue;
        }
        if nearest_recorded_parent(recorded, i) != Some(parent_idx) {
            continue;
        }
        let r = rect_of(item.bounds);
        if r[2] <= 0.0 && r[3] <= 0.0 {
            continue;
        }
        sibling_count += 1;
        width_sum += r[2].max(0.0);
        height_sum += r[3].max(0.0);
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
        crate::{
            app::{Hub, Launch, MoonframeApp},
            backends::Backends,
            hosted::Registry,
        },
        gpui_kit::{AppContext as _, Entity, TestAppContext, component::Root},
        moonframe_core::{ActionPermission, ActionScope, Data, SHELL, Workspace},
        moonframe_packages::paths::Folders,
        moonframe_providers::Natives,
        std::{cell::RefCell, fs, rc::Rc, sync::Arc},
    };

    const READ: ActionScope<'static> = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };

    #[gpui_kit::test]
    fn gpui_layout_constraints_explains_max_width_clamp_and_redraw_summary_on_live_window(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::actions::bind_keys(cx);
        });
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                init = function() return { count = 0 } end,
                update = function(state, msg)
                    if msg == "inc" then state.count += 1 end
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
                            msg = "inc",
                            semantic = { action = "panel.pick", id = "clamped-panel" },
                            ui.text { "Panel " .. tostring(state.count) },
                        },
                    }
                end,
            }"#,
        )
        .unwrap();

        let mut ws = Workspace::open(dir.path(), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(ws.trace_view(SHELL, true));
        ws.send(SHELL, SHELL, Data::from("inc"));
        ws.send(SHELL, SHELL, Data::from("noop"));

        let chrome = ws.chrome();
        let folders = Folders {
            builtin: dir.path().to_owned(),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let backends = Arc::new(Backends::for_app("inspect-constraints"));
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

        // Inspection off -> no recorded nodes.
        app.read_with(visual, |app, _| {
            assert!(!app.inspector.recording());
            assert!(app.inspector.recorded().borrow().is_empty());
        });

        // Turn on layout tracking and draw one frame.
        app.update(visual, |app, cx| {
            app.inspector.track_layout(true);
            cx.notify();
        });
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        app.read_with(visual, |app, _| {
            let recorded = app.inspector.recorded();
            let items = recorded.borrow();
            let panel = items
                .iter()
                .find(|p| p.crumb.picked_action.is_some())
                .expect("tracked clamped panel");
            let exp = app
                .inspector
                .explain_at(&app.workspace, panel.visible.center(), READ, None, true)
                .expect("causal hit")
                .expect("current revision");

            let obs = exp.layout.as_ref().expect("layout observation");
            assert!((obs.bounds[2] - 342.).abs() < 1.5, "{:?}", obs.bounds);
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

            let redraw = exp
                .cause
                .redraw_summary
                .as_ref()
                .expect("redraw summary while traced");
            assert_eq!(redraw.updates, 2);
            assert_eq!(redraw.unchanged_updates, 1);
            assert_eq!(redraw.changed_key_count, 1);
            assert_eq!(redraw.changed_state_keys, vec![("count".to_owned(), 1)]);
            // The most recent update was "noop", so last_changed_state_keys is empty.
            assert!(redraw.last_changed_state_keys.is_empty());
        });
    }
}
