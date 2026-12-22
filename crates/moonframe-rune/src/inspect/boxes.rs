//! Live box geometry captured during active Rune inspection (`asker.is_some()`)
//! so normal `settle_pick` clicks attach a real [`LayoutObservation`] without
//! needing an out-of-band `Runtime::elements()` call.

use {
    moonframe_core::{LayoutObservation, detect_clip, rect_contains_point, rects_overlap},
    rune::Live,
};

/// One rendered Moonframe node tracked only while an inspector pick is active.
pub(crate) struct InspectBox {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) parent: Option<usize>,
    pub(crate) clips: bool,
    pub(crate) is_text: bool,
    pub(crate) has_surface: bool,
    pub(crate) rect: Live<[f32; 4]>,
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    [x0, y0, (x1 - x0).max(0.), (y1 - y0).max(0.)]
}

fn is_descendant(boxes: &[InspectBox], mut idx: usize, ancestor: usize) -> bool {
    while let Some(parent) = boxes[idx].parent {
        if parent == ancestor {
            return true;
        }
        idx = parent;
    }
    false
}

fn visible_rect(boxes: &[InspectBox], idx: usize) -> [f32; 4] {
    let mut visible = boxes[idx].rect.get();
    let mut cur = boxes[idx].parent;
    while let Some(parent) = cur {
        let p = &boxes[parent];
        if p.clips {
            let clip_rect = p.rect.get();
            if clip_rect[2] > 0. || clip_rect[3] > 0. {
                visible = intersect(visible, clip_rect);
            }
        }
        cur = p.parent;
    }
    visible
}

/// Build a [`LayoutObservation`] for the picked box matching `key` from live
/// drawn rects captured during the active inspection frame.
pub(crate) fn observe_boxes(
    boxes: &[InspectBox],
    key: &str,
    point: Option<(f32, f32)>,
    focused: Option<&str>,
) -> Option<LayoutObservation> {
    let idx = boxes.iter().rposition(|b| b.key == key)?;
    let bounds = boxes[idx].rect.get();
    if bounds[2] <= 0. && bounds[3] <= 0. {
        return None;
    }
    let visible = visible_rect(boxes, idx);
    let mut obs = LayoutObservation::from_rects("rune", bounds, visible);
    obs.focused = Some(focused == Some(boxes[idx].key.as_str()));
    obs.pick_point = point.map(|(x, y)| [x, y]);

    let mut any_text = boxes[idx].is_text;
    let mut any_text_clipped = boxes[idx].is_text && obs.clipped;
    for (j, other) in boxes.iter().enumerate() {
        if j == idx {
            continue;
        }
        let other_bounds = other.rect.get();
        if other_bounds[2] <= 0. && other_bounds[3] <= 0. {
            continue;
        }
        let other_visible = visible_rect(boxes, j);
        if is_descendant(boxes, j, idx) {
            if other.is_text {
                any_text = true;
                if detect_clip(other_bounds, other_visible).0 {
                    any_text_clipped = true;
                }
            }
        } else if j > idx && other.has_surface && other_visible[2] > 0. && other_visible[3] > 0. {
            let hits = match point {
                Some((px, py)) => rect_contains_point(other_visible, [px, py]),
                None => rects_overlap(visible, other_visible),
            };
            if hits {
                obs.occluded = true;
                if obs.occluded_by.is_none() {
                    obs.occluded_by = Some(other.label.clone());
                }
            }
        }
    }
    if any_text {
        obs.label_clipped = Some(any_text_clipped);
    }

    Some(obs)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        crate::{Ui, poll, view},
        moonframe_core::{Data, SHELL},
        rune::{Env, Runtime},
        std::fs,
    };

    const FRAME: f64 = 1. / 60.;

    #[test]
    fn interactive_pick_inside_list_clips_partially_visible_row_and_label() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                subscribe = { "app/inspect" },
                init = function() return { reply = nil } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.topic == "app/inspect" and not msg.value.picking then
                        state.reply = msg.value
                    end
                end,
                view = function()
                    return ui.list {
                        id = "rows",
                        width = 180,
                        height = 40,
                        count = 3,
                        row_height = 30,
                        row = function(i)
                            return ui.row {
                                height = 30,
                                msg = "row-" .. i,
                                semantic = { action = "row.pick", id = "row-" .. i },
                                ui.text {
                                    "Row " .. i .. " label",
                                    size = "large",
                                },
                            }
                        end,
                    }
                end,
            }"#,
        )
        .unwrap();

        let ui = Ui::open(dir.path().to_owned(), None);
        let mut window = Runtime::new(ui, view, (240., 160.), Env::new(true, 1.));
        window.poll = Some(poll);
        for _ in 0..8 {
            window.frame(FRAME);
        }
        assert!(
            window.state.workspace().problems().is_empty(),
            "{:?}",
            window.state.workspace().problems()
        );

        window.update(|ui, _| ui.inspect_for(SHELL));
        for _ in 0..6 {
            window.frame(FRAME);
        }

        // Row 1 sits at y = 0..30; row 2 sits at y = 30..60 and is clipped by the
        // 40px-tall ui.list viewport down to y = 30..40 (10px visible).
        window.pointer_down(20., 35.);
        window.pointer_up(20., 35.);
        window.frame(FRAME);
        assert!(window.state.inspecting.clicked());

        for _ in 0..10 {
            window.frame(FRAME);
        }

        let state = window
            .state
            .workspace()
            .slot(SHELL)
            .unwrap()
            .state()
            .unwrap()
            .unwrap();
        let reply = state.get("reply").expect("app/inspect reply delivered");
        assert_eq!(reply.get("picked"), Some(&Data::Bool(true)));
        let report = reply.get("report").and_then(Data::as_str).expect("report");
        assert!(report.contains("clipped: bottom"), "{report}");
        assert!(report.contains("label clipped"), "{report}");

        let (owner, picked_action, obs) = window
            .state
            .take_last_pick_observation()
            .expect("host observation stored");
        assert_eq!(owner, SHELL);
        assert_eq!(
            picked_action.as_ref().map(|(_, a)| a.id.as_str()),
            Some("row-2")
        );
        assert!(obs.clipped, "{obs:?}");
        assert!(obs.clipped_edges.contains(&"bottom"), "{obs:?}");
        assert_eq!(obs.label_clipped, Some(true), "{obs:?}");
        assert!(
            (obs.bounds[3] - 30.).abs() < 1. && (obs.visible[3] - 10.).abs() < 1.,
            "{obs:?}"
        );
    }

    #[test]
    fn transparent_or_border_only_floating_stack_does_not_occlude_control() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                subscribe = { "app/inspect" },
                init = function() return { reply = nil } end,
                update = function(state, msg)
                    if type(msg) == "table" and msg.topic == "app/inspect" and not msg.value.picking then
                        state.reply = msg.value
                    end
                end,
                view = function()
                    return ui.column {
                        width = 160,
                        height = 80,
                        ui.row {
                            width = 120,
                            height = 30,
                            msg = "target",
                            semantic = { action = "item.pick", id = "under" },
                            ui.text "Visible label",
                        },
                        ui.row {
                            border = false,
                            float = { top = 0, left = 0, right = 0, bottom = 0 },
                        },
                        ui.row {
                            border = true,
                            float = { top = 0, left = 0, right = 0, bottom = 0 },
                        },
                    }
                end,
            }"#,
        )
        .unwrap();

        let ui = Ui::open(dir.path().to_owned(), None);
        let mut window = Runtime::new(ui, view, (200., 120.), Env::new(true, 1.));
        window.poll = Some(poll);
        for _ in 0..8 {
            window.frame(FRAME);
        }
        assert!(
            window.state.workspace().problems().is_empty(),
            "{:?}",
            window.state.workspace().problems()
        );

        window.update(|ui, _| ui.inspect_for(SHELL));
        for _ in 0..6 {
            window.frame(FRAME);
        }

        window.pointer_down(20., 15.);
        window.pointer_up(20., 15.);
        window.frame(FRAME);
        assert!(window.state.inspecting.clicked());

        for _ in 0..10 {
            window.frame(FRAME);
        }

        let (_, _, obs) = window
            .state
            .take_last_pick_observation()
            .expect("host observation stored");
        assert!(!obs.occluded, "{obs:?}");
        assert!(obs.occluded_by.is_none(), "{obs:?}");
    }
}
