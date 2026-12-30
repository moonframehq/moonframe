//! The actual Simple activity and the same monitor used on its own.
//! The process protocol and frame bytes have separate tests in the plugin.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, simple, tell, words},
        *,
    },
    crate::{Acting, AppLayer, Platform, Roots, ViewAct, WindowState},
    serde_json::{Value, json},
};

const NAME: &str = "live-instruments";
const SHOWN: &str = "live-instruments#shown";
const WATCH: &str = "live-instruments#shown/live-instruments-session#run";
const ENGINE: &str = "signalbench";

fn idle(ws: &mut Workspace) {
    assert!(!ws.wanted_providers().unwrap().contains(ENGINE));
    assert!(sent(ws, ENGINE).is_empty());
    assert!(ws.slot(WATCH).is_none());
}

fn opened() -> Opened {
    let (user, mut ws) = simple(NAME);
    idle(&mut ws);
    tell(&mut ws, SHELL, SHELL, json!({"activity":NAME}));
    idle(&mut ws);
    assert!(words(&ws, SHOWN).contains("Idle"));
    (user, ws)
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = ws.view_tree(SHOWN, &|_| true, &|_, _| None).unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("missing {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(SHOWN, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("no action for {label}")
    };
    ws.dispatch_press(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn message(ws: &mut Workspace, sender: &str) -> Data {
    let commands: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == ENGINE)
        .collect();
    let [(_, from, msg)] = commands.as_slice() else {
        panic!("unexpected commands {commands:?}")
    };
    assert_eq!(from, sender);
    msg.clone()
}

fn start(ws: &mut Workspace) -> i64 {
    click(ws, "Start");
    let msg = message(ws, SHOWN);
    assert_eq!(msg.get("exposure").and_then(Data::as_f64), Some(1.));
    assert!(ws.wanted_providers().unwrap().contains(ENGINE));
    msg.get("start").and_then(Data::as_i64).unwrap()
}

fn reading(id: i64, frame: usize) -> Value {
    let band = json!({"low":vec![0.15;32], "high":vec![0.85;32]});
    json!({
        "session":id, "frame":frame, "running":true, "rate":8,
        "width":640, "height":360, "samples":160, "late":3,
        "fps":7.7, "exposure":1.25, "clipped":0.125, "luma":0.53,
        "preview":vec![vec!["#db703a";32];5],
        "waveform":vec![vec![band;3];3], "scope":vec![0.25;320],
        "tones":vec![vec![5;32];3],
    })
}

fn nodes<'a>(ws: &'a Workspace, owner: &str) -> Vec<&'a Node> {
    fn flatten<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        if let Node::Stack(stack) = node {
            for child in &stack.children {
                flatten(child, out);
            }
        }
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let mut out = vec![];
    flatten(ws.slot(owner).unwrap().view().unwrap(), &mut out);
    out
}

#[test]
fn only_the_visible_guarded_activity_controls_the_exact_run() {
    let (_dir, mut ws) = opened();
    assert!(ws.agent_view(SHOWN).is_err());
    for sender in ["window-1#shown", "other"] {
        tell(&mut ws, sender, SHOWN, json!({"instrument":"start"}));
    }
    tell(&mut ws, NAME, NAME, json!({"instrument":"start"}));
    idle(&mut ws);
    let id = start(&mut ws);
    host(&mut ws, ENGINE, reading(id + 1, 1));
    assert!(words(&ws, SHOWN).contains("Starting"));
    host(&mut ws, ENGINE, reading(id, 1));
    for expected in ["Measured", "1.25×", "53.0%", "12.5%", "7.7", "640 × 360"] {
        assert!(words(&ws, SHOWN).contains(expected), "{expected}");
    }
    tell(
        &mut ws,
        "window-1#shown",
        WATCH,
        json!({"drawn":1,"width":640}),
    );
    tell(
        &mut ws,
        "window-1#shown",
        SHOWN,
        json!({"instrument":"exposure","value":1.75}),
    );
    assert!(sent(&mut ws, ENGINE).is_empty());
    tell(&mut ws, WATCH, WATCH, json!({"drawn":1,"width":640}));
    assert_eq!(
        message(&mut ws, WATCH),
        data(json!({"session":id,"drawn":1}))
    );
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"instrument":"exposure","value":1.75,"path":"/tmp/ignored"}),
    );
    assert_eq!(
        message(&mut ws, SHOWN),
        data(json!({"session":id,"exposure":1.75}))
    );
    click(&mut ws, "Stop");
    assert_eq!(message(&mut ws, WATCH), data(json!({"stop":id})));
    idle(&mut ws);
}

#[test]
fn switching_away_or_hiding_stops_even_before_the_first_picture() {
    let (_dir, mut ws) = opened();
    let id = start(&mut ws);
    tell(&mut ws, SHELL, SHELL, json!({"activity":false}));
    assert_eq!(message(&mut ws, WATCH), data(json!({"stop":id})));
    idle(&mut ws);
    host(&mut ws, ENGINE, reading(id, 3));
    tell(&mut ws, SHELL, SHELL, json!({"activity":NAME}));
    idle(&mut ws);
    let next = start(&mut ws);
    host(&mut ws, ENGINE, reading(next, 1));
    ws.set_window(WindowState {
        hidden: true,
        ..WindowState::default()
    });
    assert_eq!(message(&mut ws, WATCH), data(json!({"stop":next})));
    idle(&mut ws);
    host(&mut ws, ENGINE, json!({"session":next,"running":false}));
    ws.set_window(WindowState::default());
    assert!(words(&ws, SHOWN).contains("Start"));
    assert!(sent(&mut ws, ENGINE).is_empty());
}

#[test]
fn one_batch_per_scope_and_no_idle_or_unrelated_redraws() {
    let (_dir, mut ws) = opened();
    let revision = |ws: &Workspace| ws.slot(SHOWN).unwrap().content_revision().unwrap();
    let before = revision(&ws);
    host(&mut ws, ENGINE, reading(1, 1));
    assert_eq!(before, revision(&ws));
    let id = start(&mut ws);
    host(&mut ws, ENGINE, reading(id, 1));
    let view = nodes(&ws, SHOWN);
    let counts: Vec<_> = view
        .iter()
        .filter_map(|node| match node {
            Node::Paths(paths) => Some(paths.paths.len()),
            _ => None,
        })
        .collect();
    assert_eq!(counts.len(), 3, "preview, waveform and vectorscope");
    assert_eq!(counts[0], 160);
    assert!(counts.iter().all(|n| *n <= 500));
    assert_eq!(
        view.iter().filter(|n| matches!(n, Node::Line(_))).count(),
        3
    );
    assert!(!view.iter().any(|n| matches!(n, Node::Video(_))));
    let live = revision(&ws);
    host(&mut ws, "unrelated", json!(123));
    assert_eq!(live, revision(&ws));
    click(&mut ws, "Parade");
    click(&mut ws, "Log");
    assert!(words(&ws, SHOWN).contains("Overlay"));
    assert!(words(&ws, SHOWN).contains("Linear"));
    assert!(sent(&mut ws, ENGINE).is_empty());
}

fn isolated(shell: &str) -> Opened {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", shell);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::profile(
        root.join("app"),
        vec![
            root.join("examples/projects"),
            root.join("examples/plugins/live-instruments"),
        ],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        dir.path().to_owned(),
    );
    let ws =
        Workspace::open_with_capabilities(roots, false, None, [("video".to_owned(), true)].into());
    (dir, ws)
}

#[test]
fn native_viewer_takes_only_an_engine_ring_and_reports_its_own_stats() {
    let (_dir, mut ws) = isolated(
        r#"return mod { view = function()
        return ui.mount { "live-instruments", id = "shown", props = { shown = true } }
    end }"#,
    );
    ws.set_window(WindowState {
        platform: Platform::Macos,
        ..WindowState::default()
    });
    let id = start(&mut ws);
    let mut frame = reading(id, 1);
    frame["ring"] = json!("/tmp/unsafe");
    host(&mut ws, ENGINE, frame.clone());
    assert!(
        !nodes(&ws, SHOWN)
            .iter()
            .any(|n| matches!(n, Node::Video(_)))
    );
    frame["ring"] = json!("mfsi_0123456789ab");
    host(&mut ws, ENGINE, frame);
    assert!(nodes(&ws, SHOWN).iter().any(
        |n| matches!(n,Node::Video(v) if v.source == "mfsi_0123456789ab" && v.stats.is_some())
    ));
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"viewer":id,"fps":22.4,"latency":13.8,"live":true}),
    );
    assert!(words(&ws, SHOWN).contains("13.8 ms"));
}

#[test]
fn supplied_snapshots_are_display_only_and_malformed_scopes_fail_independently() {
    let (_dir, mut ws) = isolated(
        r##"
local monitor = use "live-instruments"
return mod {
    view = function(_, app)
        return monitor {
            width = 360, source = "Reference", reading = app.reference,
            command = "/tmp/ignored", provider = "signalbench", start = true,
        }
    end,
}"##,
    );
    let mut value = reading(3, 43);
    value["ring"] = json!("mfsi_0123456789ab");
    value["preview"] = json!([["https://invalid.example"]]);
    value["scope"] = json!(vec![0; 962]);
    value["waveform"] = json!([{"low":"bad"}]);
    host(&mut ws, "reference", value);
    let text = words(&ws, SHELL);
    assert!(
        text.contains("Supplied data") && text.contains("No frame available"),
        "{text}"
    );
    assert!(!text.contains("Measured"));
    assert!(nodes(&ws, SHELL).iter().any(|n| matches!(n, Node::Line(_))));
    assert!(
        !nodes(&ws, SHELL)
            .iter()
            .any(|n| matches!(n, Node::Video(_) | Node::Paths(_)))
    );
    host(&mut ws, "reference", reading(4, 57));
    assert!(words(&ws, SHELL).contains("57"));
    assert!(
        nodes(&ws, SHELL)
            .iter()
            .any(|n| matches!(n, Node::Paths(_)))
    );
    idle(&mut ws);
}

#[test]
#[ignore = "manual timing of a full published signal through the Simple activity"]
fn frame_cost() {
    let (_dir, mut ws) = opened();
    let id = start(&mut ws);
    for mode in ["live", "idle"] {
        if mode == "idle" {
            click(&mut ws, "Stop");
        }
        let mut samples = Vec::new();
        for frame in 1..=60 {
            let value = data(reading(id, frame));
            let now = std::time::Instant::now();
            ws.set_host(ENGINE, value);
            samples.push(now.elapsed());
        }
        samples.sort();
        println!(
            "{mode} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}
