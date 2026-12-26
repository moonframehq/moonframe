//! A diagram fits the view it ends up with, not the one it opened in: a
//! pane slides open, and a window is resized.

use {
    gpui_kit::{Entity, TestAppContext, VisualTestContext, component, px, size},
    moonframe_diagram::{
        Diagram,
        view::{Camera, DiagramView},
    },
};

/// The view alone in a window of `width`, showing three boxes.
fn shown(cx: &mut TestAppContext, width: f32) -> (Entity<DiagramView>, &mut VisualTestContext) {
    cx.update(component::init);
    let (view, cx) = cx.add_window_view(|_, cx| DiagramView::new(cx));
    cx.simulate_resize(size(px(width), px(600.)));
    let diagram: Diagram =
        moonframe_diagram::parse::mermaid::parse("flowchart LR\n a[One] --> b[Two] --> c[Three]")
            .expect("a diagram");
    cx.update(|window, cx| view.update(cx, |view, cx| view.set_diagram(diagram, window, cx)));
    cx.run_until_parked();
    (view, cx)
}

/// The camera that shows all of the diagram in a view of `width`.
fn whole(view: &DiagramView, width: f32) -> Camera {
    Camera::fit(view.layout().bounds, width, 600., 40.)
}

#[gpui_kit::test]
fn a_fit_follows_the_size_of_its_view(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, 120.);
    view.read_with(cx, |view, _| assert_eq!(view.camera(), whole(view, 120.)));
    for width in [260., 500., 900.] {
        cx.simulate_resize(size(px(width), px(600.)));
        cx.run_until_parked();
    }
    view.read_with(cx, |view, _| assert_eq!(view.camera(), whole(view, 900.)));
}

#[gpui_kit::test]
fn a_zoom_by_hand_stays_when_the_view_is_resized(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, 500.);
    view.update(cx, |view, cx| view.zoom_to(2., cx));
    let zoomed = view.read_with(cx, |view, _| view.camera());
    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(view.camera(), zoomed));
}

#[gpui_kit::test]
fn a_kept_fit_takes_in_what_others_add_until_the_user_moves(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, 500.);
    let grow = |cx: &mut VisualTestContext, text: &str| {
        let diagram: Diagram = moonframe_diagram::parse::mermaid::parse(text).expect("a diagram");
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.set_diagram(diagram, window, cx);
                view.keep_fit(cx);
            });
        });
        cx.run_until_parked();
    };
    grow(cx, "flowchart LR\n a --> b --> c --> d --> e --> f");
    view.read_with(cx, |view, _| assert_eq!(view.camera(), whole(view, 500.)));

    view.update(cx, |view, cx| view.zoom_to(2., cx));
    let zoomed = view.read_with(cx, |view, _| view.camera());
    grow(
        cx,
        "flowchart LR\n a --> b --> c --> d --> e --> f --> g --> h",
    );
    view.read_with(cx, |view, _| assert_eq!(view.camera(), zoomed));
}
