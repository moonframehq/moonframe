//! What a frame of `ui.diagram` costs while nodes are dragged: a headless
//! window with 1,000 placed nodes in view, one dragged and then 100,
//! drawn frame after frame, with labels of two words and then with ones
//! that have to wrap. And what a step of resizing the window costs, with
//! the diagram fitted and zoomed by hand. Run in release:
//!
//!   cargo test --release -p moonframe --features capture,diagram diagram::bench -- --ignored --nocapture

use {
    gpui_kit::{AppContext as _, HeadlessAppContext, px, size},
    moonframe_diagram::{
        Diagram, Edge, Node, Rect, Tone,
        view::{DiagramView, Mode, Pin},
    },
    std::{
        cell::Cell,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

fn diagram(n: usize, columns: usize, label: &str) -> Diagram {
    let mut d = Diagram::default();
    for i in 0..n {
        let mut node = Node::new(format!("n{i}"), format!("{label} {i}"));
        node.at = Some(Rect::new(
            (i % columns) as f32 * 160.0,
            (i / columns) as f32 * 90.0,
            120.0,
            50.0,
        ));
        d.nodes.push(node);
        if i > 0 && i % columns != 0 {
            d.edges.push(Edge::new(
                format!("e{i}"),
                format!("n{}", i - 1),
                format!("n{i}"),
            ));
        }
    }
    d
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_while_dragging() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    const LONG: &str = "Status line, left and right ends, number";
    for (n, columns, label) in [
        (100, 10, "Box"),
        (500, 25, "Box"),
        (1000, 40, "Box"),
        (100, 10, LONG),
        (500, 25, LONG),
        (1000, 40, LONG),
    ] {
        let mut view = None;
        let handle = cx
            .open_window(size(px(1400.0), px(900.0)), |_, cx| {
                let made = cx.new(DiagramView::new);
                view = Some(made.clone());
                made
            })
            .expect("a headless window");
        let view = view.expect("the view");
        let draw = |cx: &mut HeadlessAppContext| {
            let start = Instant::now();
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("drawn");
            start.elapsed()
        };
        cx.update_window(handle.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.set_mode(Mode::Edit, cx);
                v.set_diagram(diagram(n, columns, label), window, cx);
            });
        })
        .expect("set");
        cx.run_until_parked();
        for _ in 0..3 {
            draw(&mut cx);
        }
        // Everything in view (the whole grid, fitted, labels too small to
        // draw), then at 60 % (labels drawn, part of the grid in view).
        for fitted in [true, false] {
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    if fitted {
                        v.fit(cx)
                    } else {
                        v.zoom_to(0.6, cx)
                    }
                })
            });
            draw(&mut cx);
            let idle: Vec<Duration> = (0..30).map(|_| draw(&mut cx)).collect();
            let one: Vec<Duration> = (0..60)
                .map(|k| {
                    cx.update(|cx| {
                        view.update(cx, |v, cx| {
                            v.hold_drag(vec!["n0".into()], k as f32 * 3.0, k as f32, cx)
                        })
                    });
                    draw(&mut cx)
                })
                .collect();
            let hundred: Vec<String> = (0..100.min(n)).map(|i| format!("n{i}")).collect();
            let many: Vec<Duration> = (0..60)
                .map(|k| {
                    cx.update(|cx| {
                        view.update(cx, |v, cx| {
                            v.hold_drag(hundred.clone(), k as f32 * 3.0, k as f32, cx)
                        })
                    });
                    draw(&mut cx)
                })
                .collect();
            let zoom = cx.update(|cx| view.read(cx).camera().zoom);
            println!(
                "{n:>5} nodes, {} (zoom {:>3.0} %): idle {:>8.2?}, dragging one {:>8.2?}, dragging 100 {:>8.2?}",
                if label == LONG {
                    "long labels"
                } else {
                    "short labels"
                },
                zoom * 100.0,
                median(idle),
                median(one),
                median(many)
            );
        }
    }
}

/// A window resized at every frame, as while a pane slides open. A step is
/// the frame at the new size and the one the view then asks for, if it
/// does: a fitted diagram fits again in it, one zoomed by hand asks for
/// none.
#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_while_resizing() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    for (n, columns) in [(10, 5), (100, 10), (1000, 40)] {
        let mut view = None;
        let handle = cx
            .open_window(size(px(1400.0), px(900.0)), |_, cx| {
                let made = cx.new(DiagramView::new);
                view = Some(made.clone());
                made
            })
            .expect("a headless window");
        let view = view.expect("the view");
        cx.update_window(handle.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.set_diagram(diagram(n, columns, "Box"), window, cx);
            });
        })
        .expect("set");
        cx.run_until_parked();
        let notified = Rc::new(Cell::new(0));
        let count = notified.clone();
        let _watch = cx.update(|cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
        for fitted in [true, false] {
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    if fitted {
                        v.fit(cx)
                    } else {
                        v.zoom_to(0.6, cx)
                    }
                })
            });
            cx.run_until_parked();
            let mut steps = Vec::new();
            let mut extra = 0;
            for k in 0..120 {
                let width = 800.0 + (k % 60) as f32 * 10.0;
                let before = notified.get();
                let start = Instant::now();
                // A test build draws a dirty window as each update ends, so
                // this is every frame the new size costs.
                cx.update_window(handle.into(), |_, window, cx| {
                    window.resize(size(px(width), px(900.0)));
                    window.bounds_changed(cx);
                })
                .expect("resized");
                cx.run_until_parked();
                steps.push(start.elapsed());
                extra += usize::from(notified.get() != before);
            }
            println!(
                "{n:>5} nodes, {}: a resize step {:>8.2?}, {extra} of 120 asked for a second frame",
                if fitted {
                    "fitted"
                } else {
                    "zoomed"
                },
                median(steps)
            );
        }
    }
}

/// 1,000 nodes, as they are and with the most pins a board has, eight nodes
/// each: what the pins add to a frame.
#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_with_pins() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    let mut view = None;
    let handle = cx
        .open_window(size(px(1400.0), px(900.0)), |_, cx| {
            let made = cx.new(DiagramView::new);
            view = Some(made.clone());
            made
        })
        .expect("a headless window");
    let view = view.expect("the view");
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |v, cx| {
            v.set_diagram(diagram(1000, 40, "Box"), window, cx)
        });
    })
    .expect("set");
    cx.run_until_parked();
    let pins: Vec<Pin> = (0..50)
        .map(|n| Pin {
            id: n.to_string(),
            label: n.to_string(),
            tone: Tone::Accent,
            about: (0..8)
                .map(|i| format!("n{}", (n % 2) * 900 + n + i))
                .collect(),
        })
        .collect();
    for zoom in [None, Some(0.6)] {
        for pins in [Vec::new(), pins.clone()] {
            let count = pins.len();
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    // None open: that would move the camera.
                    v.set_pins(pins, None, cx);
                    match zoom {
                        None => v.fit(cx),
                        Some(zoom) => v.zoom_to(zoom, cx),
                    }
                })
            });
            let mut runs = Vec::new();
            for _ in 0..120 {
                let start = Instant::now();
                cx.update_window(handle.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("drawn");
                runs.push(start.elapsed());
            }
            println!(
                "1000 nodes, zoom {zoom:?}, {count:>2} pins: {:>8.2?}",
                median(runs)
            );
        }
    }
}
