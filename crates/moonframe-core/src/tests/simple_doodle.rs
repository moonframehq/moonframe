//! The pen in Simple's bar (`examples/simple/components/doodle-pad`): what is
//! drawn on its pad becomes shapes, and "Build it" sends them to the chat.
use super::{simple_plugins::simple, *};

const PAD: &str = "shell/doodle-pad#draw-1";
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
        "the pen is in the bar of a new chat"
    );
    ws.send(PAD, PAD, "open".into());
    stroke(&mut ws, &rectangle(0.1, 0.1, 0.5, 0.4));
    ws.send(
        PAD,
        PAD,
        Data::map([("msg", "label".into()), ("value", "Kitchen".into())]),
    );
    stroke(&mut ws, &ellipse(0.75, 0.3, 0.12));
    stroke(&mut ws, &[(0.1, 0.8), (0.3, 0.8), (0.5, 0.81), (0.9, 0.8)]);
    // A click selects the box again; Tab makes the circle a box.
    stroke(&mut ws, &[(0.2, 0.2), (0.2, 0.2)]);
    assert_eq!(pad_state(&ws).get("selected"), Some(&Data::Integer(1)));
    assert_eq!(kinds(&ws), ["box", "circle", "line"]);
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["box", "circle"]);
    ws.take_outbox();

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
}
