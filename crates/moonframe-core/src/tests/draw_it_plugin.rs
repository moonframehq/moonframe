//! Simple's Draw It plugin (`examples/plugins/draw-it`): what is drawn
//! becomes shapes, and "Build it" puts them in the chat's message box.
use {
    super::*,
    crate::{AppLayer, Grants, Roots, SHELL},
};

const PAD: &str = "draw-it#shown";
const ALLOWED: Grants = Grants {
    read_chats: false,
    suggest: true,
    tools: false,
    brief: false,
    start_chats: false,
    keep_chats: false,
    poke_chats: false,
    jobs: false,
    pages: false,
    trail: false,
    host: crate::Granted::NONE,
};

/// Simple with the plugin, allowed to suggest or not, and its app shown.
fn opened(grants: Grants) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/draw-it");
    let layer = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = vec![root.join("examples/projects"), plugin.clone()];
    let roots = Roots::profile(
        root.join("app"),
        packages,
        Some(layer),
        None,
        user.path().join("user"),
    )
    .granting(&plugin, grants);
    let mut ws = Workspace::open(roots, false);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List(Vec::new())),
    ]);
    ws.set_host("chat", service);
    ws.send(SHELL, SHELL, Data::map([("activity", "draw-it".into())]));
    ws.take_outbox();
    fine(&ws);
    assert_eq!(shell(&ws).get("app"), Some(&"draw-it".into()));
    (user, ws)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn shell(ws: &Workspace) -> Data {
    ws.slot(SHELL).unwrap().state().unwrap().unwrap()
}

fn pad(ws: &Workspace) -> Data {
    ws.slot(PAD).unwrap().state().unwrap().unwrap()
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
    fine(ws);
}

/// Where the layer that follows the pointer is in the view, as the place of
/// each parent among its siblings.
fn ink_layer(node: &Node) -> Option<Vec<usize>> {
    let Node::Stack(stack) = node else {
        return None;
    };
    if stack.pointer.is_some() {
        return Some(Vec::new());
    }
    stack.children.iter().enumerate().find_map(|(at, child)| {
        let mut path = ink_layer(child)?;
        path.insert(0, at);
        Some(path)
    })
}

/// Points around a rectangle, a little off as a hand draws.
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

fn kinds(ws: &Workspace) -> Vec<String> {
    let Some(Data::List(shapes)) = pad(ws).get("shapes").cloned() else {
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

/// The new chat's message box.
fn draft(ws: &Workspace) -> Data {
    let talk = ws.slot("shell/agent-chat#talk-1").unwrap();
    let state = talk.state().unwrap().unwrap();
    state.get("draft").cloned().unwrap_or_default()
}

#[test]
fn what_is_drawn_goes_in_the_chats_box_and_the_chat_shows() {
    let (_user, mut ws) = opened(ALLOWED);
    stroke(&mut ws, &rectangle(0.1, 0.1, 0.5, 0.4));
    label(&mut ws, "Kitchen");
    stroke(&mut ws, &ellipse(0.75, 0.3, 0.12));
    stroke(&mut ws, &[(0.1, 0.8), (0.3, 0.8), (0.5, 0.81), (0.9, 0.8)]);
    // A click selects the box again.
    stroke(&mut ws, &[(0.2, 0.2), (0.2, 0.2)]);
    assert_eq!(pad(&ws).get("selected"), Some(&Data::Integer(1)));
    assert_eq!(kinds(&ws), ["box", "circle", "line"]);
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["box", "circle"]);

    ws.send(PAD, PAD, "build".into());
    fine(&ws);
    // In the box, for the user to send: nothing went to an agent.
    let Data::String(text) = draft(&ws) else {
        panic!("nothing in the box");
    };
    assert!(
        text.starts_with("Build this chat's window from my drawing: 820×718 points"),
        "{text}"
    );
    assert!(text.contains("box \"Kitchen\" 82,72 328×215"), "{text}");
    assert!(text.contains("; circle "), "{text}");
    for (provider, _, msg) in ws.take_outbox() {
        assert!(provider != "chat" || msg.get("prompt").is_none(), "{msg:?}");
    }
    // The chat shows, and the app with it: opened again, its pad is empty.
    assert_eq!(shell(&ws).get("app"), None);
    assert!(ws.slot(PAD).is_none());
    ws.send(SHELL, SHELL, Data::map([("activity", "draw-it".into())]));
    fine(&ws);
    assert!(kinds(&ws).is_empty(), "{:?}", kinds(&ws));
}

/// A press belongs to the layer it began in: were that layer elsewhere once
/// the press is drawn, the rest of the stroke would be lost.
#[test]
fn the_first_press_leaves_its_layer_in_place() {
    let (_user, mut ws) = opened(ALLOWED);
    let layer = |ws: &Workspace| ink_layer(ws.slot(PAD).unwrap().view().unwrap());
    let before = layer(&ws);
    assert!(before.is_some());
    let press = Data::map([
        ("ink", true.into()),
        ("phase", "down".into()),
        ("x", Data::Number(0.2)),
        ("y", Data::Number(0.2)),
        ("width", Data::Number(640.0)),
        ("height", Data::Number(560.0)),
    ]);
    ws.send(PAD, PAD, press);
    fine(&ws);
    assert!(pad(&ws).get("live").is_some());
    assert_eq!(layer(&ws), before);
}

#[test]
fn a_short_line_stays_a_line_and_undo_takes_back_a_label() {
    let (_user, mut ws) = opened(ALLOWED);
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
    let Some(Data::List(shapes)) = pad(&ws).get("shapes").cloned() else {
        panic!("no shapes");
    };
    assert_eq!(shapes[1].get("label"), None);
    ws.send(PAD, PAD, "undo".into());
    assert_eq!(kinds(&ws), ["line"]);
}

#[test]
fn without_leave_to_suggest_the_drawing_stays_and_says_why() {
    let (_user, mut ws) = opened(Grants::default());
    stroke(&mut ws, &rectangle(0.1, 0.1, 0.5, 0.4));
    ws.send(PAD, PAD, "build".into());
    fine(&ws);
    assert_eq!(draft(&ws), "".into());
    assert_eq!(kinds(&ws), ["box"]);
    let Some(Data::String(error)) = pad(&ws).get("error").cloned() else {
        panic!("no reason given");
    };
    assert!(error.contains("chats.suggest"), "{error}");
}

#[test]
fn too_much_for_one_message_is_not_sent() {
    let (_user, mut ws) = opened(ALLOWED);
    for row in 0..6 {
        for column in 0..6 {
            let (x, y) = (
                0.02 + f64::from(column) * 0.16,
                0.02 + f64::from(row) * 0.16,
            );
            stroke(&mut ws, &rectangle(x, y, x + 0.12, y + 0.12));
        }
    }
    ws.send(PAD, PAD, "build".into());
    fine(&ws);
    assert_eq!(draft(&ws), "".into());
    assert!(pad(&ws).get("error").is_some());
}
