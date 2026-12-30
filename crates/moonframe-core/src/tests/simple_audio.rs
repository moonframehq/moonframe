//! Drive the shipped activity through Simple. No provider or audio device runs.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, simple, tell},
        *,
    },
    crate::{Acting, PickKind, Request, ViewAct, ViewTree, WindowState},
    serde_json::{Value, json},
    std::time::Instant,
};

const MOD: &str = "audio-studio";
const SHOWN: &str = "audio-studio#shown";
const WAVE: &str = "audio-studio#shown/waveform-editor#wave";
const PRESENCE: &str = "audio-studio#shown/audio-studio-presence#screen";

fn show(ws: &mut Workspace) {
    tell(ws, SHELL, SHELL, json!({"activity":MOD}));
    assert_eq!(sent(ws, "audio"), [Data::from("subscribe")]);
}

fn opened() -> Opened {
    let (user, mut ws) = simple(MOD);
    host(&mut ws, "audio", snapshot("recording"));
    tell(&mut ws, MOD, MOD, json!("record"));
    assert!(sent(&mut ws, "audio").is_empty());
    show(&mut ws);
    assert!(!tree(&ws).lines().contains("Private take"));
    ws.take_requests();
    (user, ws)
}

fn snapshot(phase: &str) -> Value {
    let peaks = |n: usize| {
        ["L", "R"].map(|name| json!({"name":name, "min":vec![-0.5;n], "max":vec![0.25;n]}))
    };
    json!({
        "event":"audio", "state":phase, "duration":10, "playhead":2.5,
        "sample_rate":48000, "bit_depth":"24-bit", "channels":2, "file_name":"Private take.wav",
        "can_undo":true, "can_redo":false, "edited":false, "looping":false,
        "inputs":[{"id":"a", "name":"Private mic", "default":true, "channels":2, "sample_rate":48000}],
        "levels":[{"name":"L", "level":-15, "peak":-9}, {"name":"R", "level":-12, "peak":-6}],
        "waveform":peaks(240), "overview":peaks(160), "view_start":0, "view_end":1
    })
}

fn publish(ws: &mut Workspace, snapshot: Value) {
    tell(ws, "provider:audio", SHOWN, snapshot);
}

fn tree(ws: &Workspace) -> ViewTree {
    ws.view_tree(SHOWN, &|_| true, &|_, _| None).unwrap()
}

#[track_caller]
fn click(ws: &mut Workspace, label: &str) {
    let view = tree(ws);
    let button = view
        .nodes
        .iter()
        .find(|n| n.local_message && n.name == label)
        .unwrap_or_else(|| panic!("missing {label} in {}", view.lines()));
    let Acting::Send { owner, action } = ws
        .view_act(SHOWN, &|_| true, &button.reference, &ViewAct::Click)
        .unwrap()
    else {
        panic!("expected a local button")
    };
    ws.dispatch(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[track_caller]
fn requested(ws: &mut Workspace, message: Value) {
    let requests: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "audio")
        .collect();
    assert_eq!(requests, [(
        "audio".to_owned(),
        SHOWN.to_owned(),
        data(message)
    )]);
}

fn left(ws: &mut Workspace) {
    let requests: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "audio")
        .collect();
    assert_eq!(requests, [(
        "audio".to_owned(),
        PRESENCE.to_owned(),
        "stop".into()
    )]);
    assert!(ws.slot(PRESENCE).is_none());
}

#[test]
fn record_and_play_need_a_click_and_stop_is_immediate() {
    let (_user, mut ws) = opened();
    publish(&mut ws, snapshot("idle"));
    assert!(sent(&mut ws, "audio").is_empty());
    click(&mut ws, "Record");
    requested(&mut ws, json!("record"));
    assert!(tree(&ws).lines().contains("Stop"));
    publish(&mut ws, snapshot("recording"));
    publish(
        &mut ws,
        json!({"reply":"record","action":"record","ok":true}),
    );
    let text = tree(&ws).lines();
    for label in ["Recording", "-6.0 dBFS", "00:02.500", "Stop"] {
        assert!(text.contains(label), "{text}");
    }
    for action in ["record", "open", "play", "delete", "undo", "save"] {
        tell(&mut ws, SHOWN, SHOWN, json!(action));
    }
    assert!(ws.take_requests().is_empty());
    assert!(sent(&mut ws, "audio").is_empty());
    click(&mut ws, "Stop");
    requested(&mut ws, json!("stop"));
    publish(&mut ws, snapshot("idle"));
    publish(&mut ws, json!({"reply":"stop","action":"stop","ok":true}));
    click(&mut ws, "Play");
    requested(&mut ws, json!("play"));
    publish(&mut ws, snapshot("playing"));
    publish(&mut ws, json!({"reply":"play","action":"play","ok":true}));
    click(&mut ws, "Pause");
    requested(&mut ws, json!("pause"));
}

#[test]
fn hide_stops_even_during_device_start_and_never_resumes() {
    let (_user, mut ws) = opened();
    publish(&mut ws, snapshot("idle"));
    click(&mut ws, "Record");
    requested(&mut ws, json!("record"));
    tell(&mut ws, SHELL, SHELL, json!({"activity":false}));
    left(&mut ws);
    assert!(ws.slot(SHOWN).is_none());
    show(&mut ws);
    assert!(!tree(&ws).lines().contains("Private take"));
    let mut live = snapshot("recording");
    live["confirm_visible"] = json!(true);
    publish(&mut ws, live);
    requested(&mut ws, json!("visible"));
    ws.set_window(WindowState {
        hidden: true,
        ..WindowState::default()
    });
    left(&mut ws);
    assert!(ws.slot(WAVE).is_none());
    ws.set_window(WindowState::default());
    requested(&mut ws, json!("subscribe"));
    assert!(!tree(&ws).lines().contains("Private take"));
}

#[test]
fn generated_windows_cannot_record_read_a_take_or_forge_a_file() {
    let (_user, mut ws) = opened();
    publish(&mut ws, snapshot("idle"));
    assert!(ws.agent_view(SHOWN).is_err());
    assert!(ws.agent_view(WAVE).is_err());
    for msg in [
        json!("record"),
        json!({"picked":"fake","path":"/private.wav"}),
        json!({"action":"record"}),
        json!({"msg":"record"}),
    ] {
        ws.send("window-9#shown", SHOWN, data(msg));
    }
    assert!(sent(&mut ws, "audio").is_empty());
    assert!(ws.take_requests().is_empty());
    let state = format!("{:?}", ws.window_state(MOD, Some("shown")));
    for private in [
        "Private take",
        "Private mic",
        "levels",
        "waveform\"",
        "overview",
        "sample_rate",
    ] {
        assert!(!state.contains(private), "{state}");
    }
}

#[test]
fn drag_selects_once_and_edits_use_native_history() {
    let (_user, mut ws) = opened();
    publish(&mut ws, snapshot("idle"));
    for (phase, x) in [("down", 0.75), ("move", 0.5), ("move", 0.25)] {
        tell(
            &mut ws,
            WAVE,
            WAVE,
            json!({"wf":"lanes","phase":phase,"width":500,"x":x}),
        );
        assert!(sent(&mut ws, "audio").is_empty());
    }
    tell(
        &mut ws,
        WAVE,
        WAVE,
        json!({"wf":"lanes","phase":"up","width":500,"x":0.25}),
    );
    requested(&mut ws, json!({"action":"select","start":2.5,"end":7.5}));
    let mut selected = snapshot("idle");
    selected["selection"] = json!({"start":2.5,"end":7.5});
    publish(&mut ws, selected);
    click(&mut ws, "Crop");
    requested(&mut ws, json!("crop"));
    publish(&mut ws, snapshot("idle"));
    click(&mut ws, "Undo");
    requested(&mut ws, json!("undo"));
    let mut undone = snapshot("idle");
    undone["can_redo"] = json!(true);
    publish(&mut ws, undone);
    click(&mut ws, "Redo");
    requested(&mut ws, json!("redo"));
    tell(
        &mut ws,
        WAVE,
        WAVE,
        json!({"wf":"ruler","phase":"down","x":0.5}),
    );
    requested(
        &mut ws,
        json!({"action":"seek","seconds":5,"clear_selection":true}),
    );
}

#[test]
fn only_a_matching_picker_answer_reaches_the_provider() {
    let (_user, mut ws) = opened();
    let mut edited = snapshot("idle");
    edited["edited"] = json!(true);
    publish(&mut ws, edited);
    click(&mut ws, "Open WAV");
    assert!(ws.take_requests().is_empty());
    click(&mut ws, "Choose WAV");
    let requests = ws.take_requests();
    let [(from, Request::Pick(open))] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(from, SHOWN);
    assert_eq!(open.kind, PickKind::Open);
    assert_eq!(open.types, ["wav"]);
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"picked":"guess","paths":["/bad.wav"]}),
    );
    ws.send("app:pick", SHOWN, open.answer(None));
    assert!(sent(&mut ws, "audio").is_empty());
    publish(&mut ws, snapshot("idle"));
    for (label, kind, path) in [
        ("Open WAV", PickKind::Open, "/in.WAV"),
        ("Save WAV", PickKind::Save, "/out.wav"),
    ] {
        click(&mut ws, label);
        let requests = ws.take_requests();
        let [(from, Request::Pick(pick))] = requests.as_slice() else {
            panic!("{requests:?}")
        };
        assert_eq!(from, SHOWN);
        assert_eq!(pick.kind, kind);
        let action = if kind == PickKind::Open {
            "open"
        } else {
            "save"
        };
        let answer = pick.answer(Some(vec![path.into()]));
        ws.send("app:pick", SHOWN, answer.clone());
        requested(&mut ws, json!({"action":action,"path":path}));
        ws.send("app:pick", SHOWN, answer);
        assert!(sent(&mut ws, "audio").is_empty());
        publish(&mut ws, json!({"reply":action,"action":action,"ok":true}));
        assert!(!format!("{:?}", ws.slot(SHOWN).unwrap().state()).contains(path));
    }
}

#[test]
fn unrelated_publications_leave_idle_studio_and_peaks_cached() {
    let (_user, mut ws) = opened();
    publish(&mut ws, snapshot("idle"));
    let revisions =
        |ws: &Workspace| [SHOWN, WAVE].map(|key| ws.slot(key).unwrap().action_revision(key));
    let before = revisions(&ws);
    for i in 0..20 {
        host(
            &mut ws,
            "audio",
            json!({"state":"recording","available":true,"other":i}),
        );
    }
    assert_eq!(before, revisions(&ws));
    assert!(sent(&mut ws, "audio").is_empty());
}

#[test]
#[ignore = "manual release timing of provider messages through the stereo editor"]
fn stereo_frame_cost() {
    let (_user, mut ws) = opened();
    for phase in ["recording", "playing"] {
        let mut samples = Vec::new();
        for i in 0..60 {
            let mut event = snapshot(phase);
            event["playhead"] = json!(i as f64 / 10.0);
            if phase == "recording" {
                event["recording_range"] = json!({"start":0,"end":event["playhead"]});
                event["waveform"][0]["max"][i] = json!(0.75);
            }
            let event = data(event);
            let start = Instant::now();
            ws.send("provider:audio", SHOWN, event);
            samples.push(start.elapsed());
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(sent(&mut ws, "audio").is_empty());
        samples.sort();
        println!(
            "{phase} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[56]
        );
    }
}
