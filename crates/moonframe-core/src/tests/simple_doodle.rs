//! The pen in Simple's bar (`examples/simple/components/doodle-pad`): what is
//! drawn on its pad becomes shapes, and "Build it" sends them to the chat.
use super::{
    simple_plugins::{simple, sized},
    *,
};

const PAD: &str = "shell/doodle-pad#draw";
const TALK: &str = "shell/agent-chat#talk-1";

fn ready() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List(Vec::new())),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
    (dir, ws)
}

/// Draws a stroke through `points`, fractions of a 640 by 560 pad.
fn stroke(ws: &mut Workspace, points: &[(f64, f64)]) {
    let last = points.len() - 1;
    for (index, (x, y)) in points.iter().enumerate() {
        let phase = match index {
            0 => "down",
            _ if index == last => "up",
            _ => "move",
        };
        let msg = Data::map([
            ("ink", true.into()),
            ("phase", phase.into()),
            ("x", Data::Number(*x)),
            ("y", Data::Number(*y)),
            ("width", Data::Number(640.0)),
            ("height", Data::Number(560.0)),
        ]);
        ws.send(PAD, PAD, msg);
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Points around a rectangle, or an ellipse, a little off as a hand draws.
fn rectangle(left: f64, top: f64, right: f64, bottom: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for step in 0..=10 {
        let t = f64::from(step) / 10.0;
        out.push((left + (right - left) * t, top + 0.002 * t));
    }
    for step in 1..=10 {
        let t = f64::from(step) / 10.0;
        out.push((right, top + (bottom - top) * t));
    }
    for step in 1..=10 {
        let t = f64::from(step) / 10.0;
        out.push((right - (right - left) * t, bottom));
    }
    for step in 1..=9 {
        let t = f64::from(step) / 10.0;
        out.push((left + 0.003, bottom - (bottom - top) * t));
    }
    out
}

fn ellipse(cx: f64, cy: f64, r: f64) -> Vec<(f64, f64)> {
    (0..36)
        .map(|step| {
            let angle = f64::from(step) / 36.0 * std::f64::consts::TAU;
            (cx + angle.cos() * r * 0.875, cy + angle.sin() * r)
        })
        .collect()
}

fn label(ws: &mut Workspace, text: &str) {
    let msg = Data::map([("msg", "label".into()), ("value", text.into())]);
    ws.send(PAD, PAD, msg);
}

fn pad_state(ws: &Workspace) -> Data {
    ws.slot(PAD).unwrap().state().unwrap().unwrap()
}

fn kinds(ws: &Workspace) -> Vec<String> {
    let Some(Data::List(shapes)) = pad_state(ws).get("shapes").cloned() else {
        return Vec::new();
    };
    shapes
        .iter()
        .filter_map(|shape| match shape.get("kind") {
            Some(Data::String(kind)) => Some(kind.to_string()),
            _ => None,
        })
        .collect()
}

#[test]
fn what_is_drawn_becomes_shapes_and_build_sends_them_to_the_chat() {
    let (_dir, mut ws) = ready();
    assert!(
        ws.slot(PAD).is_some(),
        "the pen's pad is drawn with a new chat"
    );
    ws.send(PAD, PAD, "open".into());
    stroke(&mut ws, &rectangle(0.1, 0.1, 0.5, 0.4));
    label(&mut ws, "Kitchen");
    stroke(&mut ws, &ellipse(0.75, 0.3, 0.12));
    stroke(&mut ws, &[(0.1, 0.8), (0.3, 0.8), (0.5, 0.81), (0.9, 0.8)]);
    // A click selects the box again; Tab makes the circle a box.
    stroke(&mut ws, &[(0.2, 0.2), (0.2, 0.2)]);
    assert_eq!(pad_state(&ws).get("selected"), Some(&Data::Integer(1)));
    assert_eq!(kinds(&ws), ["box", "circle", "line"]);
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["box", "circle"]);
    ws.take_outbox();

    // What the user was writing stays, for after the drawing.
    let draft = Data::map([("msg", "draft".into()), ("value", "and a dark mode".into())]);
    ws.send(TALK, TALK, draft);
    ws.send(PAD, PAD, "build".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    // The chat starts, its first prompt the shapes in the window's points.
    let out = ws.take_outbox();
    assert!(
        out.iter()
            .any(|(_, from, msg)| from == TALK && msg.get("start").is_some())
    );
    let talk = ws.slot(TALK).unwrap().state().unwrap().unwrap();
    let Some(Data::String(prompt)) = talk.get("waiting").and_then(|w| w.get("prompt")).cloned()
    else {
        panic!("no prompt waits for the chat");
    };
    assert!(
        prompt.starts_with("Build the window from my drawing"),
        "{prompt}"
    );
    assert!(
        prompt.contains("- box \"Kitchen\": x 82, y 68, 328 × 204"),
        "{prompt}"
    );
    assert!(prompt.contains("- circle: "), "{prompt}");
    assert!(kinds(&ws).is_empty(), "the pad is cleared");
    assert_eq!(talk.get("draft"), Some(&"and a dark mode".into()));
}

#[test]
fn a_short_line_stays_a_line_and_undo_takes_back_a_label() {
    let (_dir, mut ws) = ready();
    ws.send(PAD, PAD, "open".into());
    // About 20 pixels: it ends near where it began, and is still straight.
    stroke(&mut ws, &[(0.1, 0.5), (0.115, 0.5), (0.13, 0.5)]);
    stroke(&mut ws, &rectangle(0.4, 0.1, 0.8, 0.4));
    assert_eq!(kinds(&ws), ["line", "box"]);
    // Each key of a label is one step to undo, and the label goes first.
    label(&mut ws, "S");
    label(&mut ws, "Sh");
    label(&mut ws, "Shop");
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["line", "box"]);
    let Some(Data::List(shapes)) = pad_state(&ws).get("shapes").cloned() else {
        panic!("no shapes");
    };
    assert_eq!(shapes[1].get("label"), None);
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["line"]);
}

#[test]
fn closing_the_pad_gives_a_launcher_its_room_back() {
    let (_dir, mut ws) = ready();
    let grows = |ws: &mut Workspace| -> Vec<crate::Room> {
        ws.take_requests()
            .into_iter()
            .filter_map(|(_, asked)| match asked {
                crate::Request::Grow(room) => Some(room),
                _ => None,
            })
            .collect()
    };
    ws.take_requests();
    // A chat's window is large enough: the pad asks nothing.
    ws.send(PAD, PAD, "open".into());
    assert!(grows(&mut ws).is_empty());
    ws.send(PAD, PAD, "close".into());
    assert!(grows(&mut ws).is_empty());
    sized(&mut ws, 680, 184);
    ws.take_requests();
    ws.send(PAD, PAD, "open".into());
    assert_eq!(grows(&mut ws).len(), 1, "a launcher grows for the pad");
    ws.send(PAD, PAD, "close".into());
    assert_eq!(grows(&mut ws), [crate::Room::Back]);
}
