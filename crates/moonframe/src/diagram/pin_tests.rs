//! Pins on a diagram's nodes, clicked and moved as a user does, and what the
//! view's owner hears of it.

use {
    gpui_kit::{
        Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, component,
        point, px, size,
    },
    moonframe_diagram::{
        Diagram, Node, Rect, Tone,
        view::{DiagramEvent, DiagramView, Mode, Pin, Spots},
    },
    std::{cell::RefCell, rc::Rc, time::Duration},
};

type Heard = Rc<RefCell<Vec<DiagramEvent>>>;

fn pin(id: &str, about: &str) -> Pin {
    Pin {
        id: id.to_owned(),
        label: id.to_owned(),
        tone: Tone::Accent,
        about: vec![about.to_owned()],
    }
}

/// Two boxes, `far` out of a view of 800 by 600, and what it says of pins.
fn shown(cx: &mut TestAppContext) -> (Entity<DiagramView>, Heard, &mut VisualTestContext) {
    cx.update(component::init);
    let (view, cx) = cx.add_window_view(|_, cx| DiagramView::new(cx));
    cx.simulate_resize(size(px(800.), px(600.)));
    let mut diagram = Diagram::default();
    for (id, x) in [("near", 100.), ("far", 5_000.)] {
        let mut node = Node::new(id, id);
        node.at = Some(Rect::new(x, 100., 200., 50.));
        diagram.nodes.push(node);
    }
    let heard = Heard::default();
    let keep = heard.clone();
    cx.update(|window, cx| {
        cx.subscribe(&view, move |_, event: &DiagramEvent, _| {
            if matches!(event, DiagramEvent::Pin(_) | DiagramEvent::Spots { .. }) {
                keep.borrow_mut().push(event.clone());
            }
        })
        .detach();
        view.update(cx, |view, cx| {
            view.set_diagram(diagram, window, cx);
            view.set_mode(Mode::Edit, cx);
            view.set_pins(vec![pin("1", "near"), pin("2", "far")], None, cx);
        });
    });
    cx.run_until_parked();
    // The camera as it is before any fit: the world 40 pixels in.
    view.update(cx, |view, cx| view.zoom_to(1., cx));
    cx.run_until_parked();
    (view, heard, cx)
}

fn open(view: &Entity<DiagramView>, id: Option<&str>, cx: &mut VisualTestContext) {
    open_again(view, id, 0, cx);
}

fn open_again(view: &Entity<DiagramView>, id: Option<&str>, time: i64, cx: &mut VisualTestContext) {
    let id = id.map(|id| (id.to_owned(), time));
    view.update(cx, |view, cx| {
        view.set_pins(vec![pin("1", "near"), pin("2", "far")], id, cx);
    });
    cx.run_until_parked();
}

fn scroll(cx: &mut VisualTestContext, x: f32) {
    cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(x), px(0.))),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

/// Where `id` is on screen.
fn on_screen(view: &Entity<DiagramView>, id: &str, cx: &mut VisualTestContext) -> Rect {
    view.read_with(cx, |view, _| {
        view.camera().rect_to_screen(view.layout().nodes[id])
    })
}

fn spots(id: &str, rect: Rect) -> DiagramEvent {
    DiagramEvent::Spots {
        id: id.to_owned(),
        spots: Some(Spots {
            rect,
            width: 800.,
            height: 600.,
        }),
    }
}

#[gpui_kit::test]
fn a_click_tells_the_pin_and_opening_one_brings_its_node_into_view(cx: &mut TestAppContext) {
    let (view, heard, cx) = shown(cx);
    let node = {
        open(&view, Some("1"), cx);
        let node = on_screen(&view, "near", cx);
        assert_eq!(heard.take(), [spots("1", node)]);
        node
    };
    let on_pin = point(px(node.right() - 12.), px(node.y + 4.));
    cx.simulate_click(on_pin, Modifiers::default());
    assert_eq!(heard.take(), [DiagramEvent::Pin("1".to_owned())]);
    // Opened again where it is, it is told again, or its card would not come.
    open_again(&view, Some("1"), 1, cx);
    assert_eq!(heard.take(), [spots("1", node)]);
    // It chose no node and began no drag.
    view.read_with(cx, |view, _| assert!(view.selected().is_empty()));

    assert!(on_screen(&view, "far", cx).x > 800.);
    open(&view, Some("2"), cx);
    let far = on_screen(&view, "far", cx);
    assert!(far.x > 0. && far.right() < 800., "{far:?}");
    assert_eq!(heard.take(), [spots("2", far)]);
}

#[gpui_kit::test]
fn a_view_on_the_move_says_so_once_and_where_it_came_to_rest(cx: &mut TestAppContext) {
    let (view, heard, cx) = shown(cx);
    open(&view, Some("1"), cx);
    heard.take();
    for _ in 0..5 {
        scroll(cx, -20.);
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    let moving = DiagramEvent::Spots {
        id: "1".to_owned(),
        spots: None,
    };
    assert_eq!(heard.take(), [moving]);
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let rest = on_screen(&view, "near", cx);
    assert_eq!(heard.take(), [spots("1", rest)]);
    // At rest nothing more is told, nor once it is closed.
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    open(&view, None, cx);
    scroll(cx, -20.);
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(heard.take(), []);
}

#[gpui_kit::test]
fn the_open_pin_waiting_at_the_edge_brings_its_node_back(cx: &mut TestAppContext) {
    let (view, heard, cx) = shown(cx);
    open(&view, Some("1"), cx);
    scroll(cx, -3_000.);
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    heard.take();
    let away = on_screen(&view, "near", cx);
    assert!(away.right() < 0.);
    cx.simulate_click(point(px(16.), px(away.center().y)), Modifiers::default());
    cx.run_until_parked();
    let back = on_screen(&view, "near", cx);
    assert!(back.x > 0. && back.right() < 800., "{back:?}");
    let told = heard.take();
    assert!(
        !told.contains(&DiagramEvent::Pin("1".to_owned())),
        "{told:?}"
    );
}
