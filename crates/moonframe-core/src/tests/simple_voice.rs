//! The mic beside Send in Simple's chats (`voice-mode`), which the Voice
//! plugin turns on, with what the `voice` provider would say.
use {
    super::{simple_plugins::sized, *},
    crate::{AppLayer, Roots, SHELL},
};

const TALK: &str = "shell/agent-chat#talk-1";
const MIC: &str = "shell/agent-chat#talk-1/voice-mode#voice-1";
const ANSWERS: &str = "shell/agent-chat#talk-1/voice-mode#voice-1/voice-answers#answers-voice-1-1";

fn voice() -> Data {
    let json = r#"{ "looked": true, "chosen": true, "state": "off", "muted": false, "level": 0,
        "engines": [
            { "name": "parakeet", "title": "Parakeet", "kind": "parakeet", "remote": false, "ready": false,
              "model": { "state": "missing", "percent": 0, "size": 740000000 } },
            { "name": "tinyasr", "title": "TinyASR", "kind": "tinyasr", "remote": false, "ready": false,
              "model": { "state": "missing", "percent": 0, "size": 34200000 }, "language": "fr", "languages": [
                { "id": "en", "name": "English", "pack": "en-ru-uk", "ready": true, "size": 35300000 },
                { "id": "fr", "name": "Français", "pack": "fr-de", "ready": false, "size": 34200000 }] }],
        "voices": [{ "name": "local", "title": "Supertonic", "kind": "local", "remote": false, "ready": false,
            "voices": [], "model": { "state": "missing", "percent": 0, "size": 360000000 } }],
        "listen": "parakeet", "speak": "local", "language": "fr",
        "languages": [{ "id": "en", "name": "English" }, { "id": "fr", "name": "French" }],
        "speed": 1, "pause": 0.9, "interrupt": false, "sampling": false,
        "servers": [], "finding": false }"#;
    data(&serde_json::from_str(json).unwrap())
}

fn simple(enabled: bool) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let controls = root.join("examples/plugins/voice/voice-chat");
    let mut packages = vec![controls.clone(), root.join("examples/projects")];
    if enabled {
        packages.push(root.join("examples/plugins/voice"));
    }
    let folder = user.path().join("user");
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, folder);
    let mut ws = Workspace::open(roots.trusting(&controls), false);
    sized(&mut ws, 900, 700);
    assert!(ws.slot(TALK).is_some());
    assert!(ws.slot(MIC).is_none(), "a mic with nothing to listen");
    ws.set_host("voice", voice());
    fine(&ws);
    assert_eq!(ws.slot(MIC).is_some(), enabled);
    ws.take_outbox();
    (user, ws)
}

#[test]
fn a_lingering_provider_cannot_put_the_mic_back_when_voice_is_off() {
    let (_dir, ws) = simple(false);
    assert!(ws.slot(TALK).is_some());
}

fn talking() -> (tempfile::TempDir, Workspace) {
    simple(true)
}

fn data(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(on) => (*on).into(),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(whole) => Data::Integer(whole),
            None => Data::Number(number.as_f64().unwrap()),
        },
        serde_json::Value::String(text) => text.as_str().into(),
        serde_json::Value::Array(list) => Data::List(list.iter().map(data).collect()),
        serde_json::Value::Object(map) => {
            Data::map(map.iter().map(|(key, value)| (key.as_str(), data(value))))
        },
    }
}

fn json(value: &Data) -> serde_json::Value {
    match value {
        Data::Bool(on) => (*on).into(),
        Data::Integer(whole) => (*whole).into(),
        Data::Number(number) => (*number).into(),
        Data::String(text) => text.to_string().into(),
        Data::List(list) => list.iter().map(json).collect(),
        Data::Map(map) => {
            let fields = map
                .iter()
                .map(|(key, value)| (key.to_string(), json(value)));
            serde_json::Value::Object(fields.collect())
        },
        _ => serde_json::Value::Null,
    }
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// What goes out as `to` hears `msg`, as `(provider, message)`.
fn hears(ws: &mut Workspace, to: &str, msg: &str) -> Vec<(String, serde_json::Value)> {
    ws.send(
        "provider:voice",
        to,
        data(&serde_json::from_str(msg).unwrap()),
    );
    fine(ws);
    sent(ws)
}

fn sent(ws: &mut Workspace) -> Vec<(String, serde_json::Value)> {
    (ws.take_outbox().into_iter())
        .map(|(to, _, msg)| (to, json(&msg)))
        .collect()
}

fn mic_button(ws: &Workspace) -> &crate::Stack {
    let Node::Stack(row) = ws.slot(MIC).unwrap().view().unwrap() else {
        panic!("mic row")
    };
    let Node::Stack(button) = &row.children[0] else {
        panic!("mic button")
    };
    button
}

fn activate_mic(ws: &mut Workspace) {
    let button = mic_button(ws);
    assert!(!button.accessible_name().is_empty());
    let Some(Action::Send { to: None, msg }) = &button.action else {
        panic!("missing accessible mic action")
    };
    ws.send(MIC, MIC, msg.clone());
}

fn on(ws: &mut Workspace) {
    activate_mic(ws);
    let asked = sent(ws);
    assert_eq!(asked, [(
        "voice".into(),
        serde_json::json!({ "start": true })
    )]);
    hears(
        ws,
        MIC,
        r#"{ "reply": "voice", "action": "start", "ok": true }"#,
    );
    let mut now = json(&voice());
    now["state"] = "listening".into();
    now["owner"] = MIC.into();
    ws.set_host("voice", data(&now));
    fine(ws);
    ws.take_outbox();
}

#[test]
fn the_first_tap_asks_before_anything_is_downloaded_or_heard() {
    let (_dir, mut ws) = talking();
    ws.send(MIC, MIC, "setup".into());
    fine(&ws);
    assert!(
        sent(&mut ws)
            .iter()
            .all(|(_, msg)| msg.get("start").is_none())
    );
    let shown =
        |ws: &Workspace, slot: &str| format!("{:?}", ws.slot(slot).unwrap().view().unwrap());
    let both = format!("{MIC}/speech-models#both");
    assert!(shown(&ws, &both).contains("Accept and Download 1.1 GB"));
    let ask = serde_json::json!({ "listen": "parakeet", "speak": "local" });
    ws.send(&both, &both, data(&serde_json::json!({ "fetch": ask })));
    assert_eq!(sent(&mut ws), [
        ("voice".into(), serde_json::json!({ "download": ask })),
        ("voice".into(), serde_json::json!({ "use": ask })),
    ]);

    // What is there already is not downloaded again.
    let mut half = json(&voice());
    half["chosen"] = false.into();
    half["voices"][0]["model"]["state"] = "ready".into();
    ws.set_host("voice", data(&half));
    assert!(shown(&ws, &both).contains("Accept and Download 740 MB"));

    // Dictation needs no voice, and only the pack of what the user speaks.
    let light = format!("{MIC}/speech-models#light");
    assert!(shown(&ws, &light).contains("Accept and Download 35 MB"));
    assert!(shown(&ws, MIC).contains("Hears Français"));
    let ask = serde_json::json!({ "listen": "tinyasr", "language": "fr" });
    ws.send(&light, &light, data(&serde_json::json!({ "fetch": ask })));
    let picked = serde_json::json!({ "listen": "tinyasr", "speak": "local" });
    assert_eq!(sent(&mut ws), [
        ("voice".into(), serde_json::json!({ "download": ask })),
        ("voice".into(), serde_json::json!({ "use": picked })),
    ]);
}

#[test]
fn the_settings_page_picks_a_language_and_deletes_a_model_only_when_sure() {
    const PAGE: &str = "voice-settings";
    const MODELS: &str = "voice-settings/speech-models#models";
    let (_dir, mut ws) = talking();
    let page = |ws: &Workspace| format!("{:?}", ws.slot(PAGE).unwrap().view().unwrap());
    let models = |ws: &Workspace| format!("{:?}", ws.slot(MODELS).unwrap().view().unwrap());
    // Parakeet finds the language itself.
    assert!(!page(&ws).contains("You speak"));
    assert!(models(&ws).contains("Parakeet") && models(&ws).contains("Supertonic"));

    let mut now = json(&voice());
    now["listen"] = "tinyasr".into();
    ws.set_host("voice", data(&now));
    fine(&ws);
    ws.take_outbox();
    assert!(page(&ws).contains("You speak"));
    ws.send(PAGE, PAGE, Data::map([("menu", "hears".into())]));
    let open = page(&ws);
    assert!(
        open.contains("Search…") && open.contains("\"fr\""),
        "{open}"
    );
    for (typed, none) in [("engl", false), ("klingon", true)] {
        let find = Data::map([("find", "hears".into()), ("value", typed.into())]);
        ws.send(PAGE, PAGE, find);
        let found = page(&ws);
        assert_eq!(found.contains("No language of that name"), none, "{typed}");
    }
    ws.send(PAGE, PAGE, Data::map([("hears", "en".into())]));
    let hears = serde_json::json!({ "use": { "hears": "en" } });
    assert_eq!(sent(&mut ws), [("voice".into(), hears)]);

    // What takes up room is listed though another language is picked.
    let shown = models(&ws);
    assert!(
        shown.contains("TinyASR: Français") && shown.contains("TinyASR: English"),
        "{shown}"
    );
    assert!(!shown.contains("Parakeet"), "{shown}");
    // One under way goes on in sight once another language is picked.
    let english = now["engines"][1]["languages"][0].clone();
    now["engines"][1]["languages"][0]["ready"] = false.into();
    now["engines"][1]["languages"][0]["model"] =
        serde_json::json!({ "state": "downloading", "percent": 40, "size": 35300000 });
    ws.set_host("voice", data(&now));
    let shown = models(&ws);
    assert!(
        shown.contains("TinyASR: English") && shown.contains("Downloading"),
        "{shown}"
    );
    now["engines"][1]["languages"][0] = english;
    // A download that failed says why.
    now["engines"][1]["model"]["error"] = "No room on the disk.".into();
    ws.set_host("voice", data(&now));
    assert!(models(&ws).contains("No room on the disk."));
    let ask = serde_json::json!({ "listen": "tinyasr", "language": "en" });
    let press = data(&serde_json::json!({ "delete": "tinyasr en-ru-uk", "ask": ask }));
    ws.send(MODELS, MODELS, press.clone());
    assert!(sent(&mut ws).is_empty());
    assert!(models(&ws).contains("Delete It"));
    ws.send(MODELS, MODELS, press);
    assert_eq!(sent(&mut ws), [(
        "voice".into(),
        serde_json::json!({ "remove": ask })
    )]);
}

#[test]
fn what_is_said_is_sent_and_what_is_typed_stays() {
    let (_dir, mut ws) = talking();
    on(&mut ws);
    let typed = Data::map([("msg", "draft".into()), ("value", "half a thought".into())]);
    ws.send(TALK, TALK, typed);
    ws.take_outbox();
    let out = hears(
        &mut ws,
        MIC,
        r#"{ "reply": "voice", "said": "Plan a trip" }"#,
    );
    let (_, start) = out
        .iter()
        .find(|(_, msg)| msg.get("start").is_some())
        .unwrap();
    let brief = start["context"].as_str().unwrap();
    assert!(brief.contains("a few short sentences in French"), "{brief}");
    let state = ws.slot(TALK).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("draft"), Some(&"half a thought".into()));
    let waiting = state.get("waiting").unwrap();
    assert_eq!(waiting.get("prompt"), Some(&"Plan a trip".into()));
    // Typed, a `!` before it would run it as a command.
    assert_eq!(waiting.get("typed"), None);
}

#[test]
fn a_tap_that_ends_it_keeps_what_was_said_and_shows_what_went_wrong() {
    let (_dir, mut ws) = talking();
    on(&mut ws);
    let mut now = json(&voice());
    now["owner"] = MIC.into();
    let shown = |ws: &mut Workspace, state: &str, flag: &str| {
        let mut now = now.clone();
        now["state"] = state.into();
        now[flag] = true.into();
        ws.set_host("voice", data(&now));
        fine(ws);
        let mic = format!("{:?}", ws.slot(MIC).unwrap().view().unwrap());
        let chat = format!("{:?}", ws.slot(TALK).unwrap().view().unwrap());
        (mic, chat)
    };
    let tap = |msg: &str| format!("{:?}", Data::from(msg));
    let (mic, _) = shown(&mut ws, "hearing", "looked");
    assert!(mic.contains(&tap("finish")), "{mic}");
    // Another tap drops it.
    let (mic, chat) = shown(&mut ws, "transcribing", "finishing");
    assert!(
        mic.contains(&tap("end")) && !mic.contains(&tap("finish")),
        "{mic}"
    );
    assert!(chat.contains("Writing down what you said"));
    let (mic, chat) = shown(&mut ws, "listening", "silent");
    assert!(mic.contains("mic-off"), "{mic}");
    assert!(chat.contains("No sound from the microphone"));
    let (_, chat) = shown(&mut ws, "listening", "missed");
    assert!(chat.contains("No words in that"));
    ws.take_outbox();
    activate_mic(&mut ws);
    assert_eq!(sent(&mut ws), [(
        "voice".into(),
        serde_json::json!({ "finish": true })
    )]);
}

#[test]
fn losing_a_press_stops_capture_without_releasing_or_sending() {
    use crate::{Held, PointerPhase, Travel};
    let (_dir, mut ws) = talking();
    let Node::Stack(target) = &mic_button(&ws).children[0] else {
        panic!("mic target")
    };
    let pointer = target.pointer.as_ref().unwrap();
    let at = Travel {
        x: 0.5,
        y: 0.5,
        dx: 0.,
        dy: 0.,
        width: 26.,
        height: 26.,
    };
    let down = pointer
        .press_message(PointerPhase::Down, &at, "left", 1, Held::default())
        .unwrap();
    let cancel = pointer.cancel_message(&at, "left", 1).unwrap();
    let up = pointer
        .press_message(PointerPhase::Up, &at, "left", 1, Held::default())
        .unwrap();
    ws.send(MIC, MIC, down);
    assert_eq!(sent(&mut ws), [(
        "voice".into(),
        serde_json::json!({"start":true,"hold":true})
    )]);
    ws.send(MIC, MIC, cancel);
    assert_eq!(sent(&mut ws), [(
        "voice".into(),
        serde_json::json!({"stop":true})
    )]);
    ws.send(MIC, MIC, up);
    assert!(sent(&mut ws).is_empty());
    let plain = crate::Pointer {
        press: Some("drag".into()),
        ..Default::default()
    };
    assert!(plain.cancel_message(&at, "left", 1).is_none());
}

#[test]
fn a_hold_sends_text_even_for_a_spoken_stop_and_keeps_the_draft() {
    let (_dir, mut ws) = talking();
    use crate::{Held, PointerPhase, Travel};
    let press = |ws: &mut Workspace, phase: PointerPhase, button: &str| {
        // As in the renderer, look up the same path after each redraw,
        // including a release outside the original bounds.
        let Node::Stack(icon) = &mic_button(ws).children[0] else {
            panic!("mic target")
        };
        assert!(!icon.clickable(), "only the parent has a click action");
        let travel = Travel {
            x: if phase == PointerPhase::Down {
                0.5
            } else {
                1.2
            },
            y: 0.5,
            dx: 0.0,
            dy: 0.0,
            width: 26.0,
            height: 26.0,
        };
        let msg = icon
            .pointer
            .as_ref()
            .unwrap()
            .press_message(phase, &travel, button, 1, Held::default())
            .unwrap();
        ws.send(MIC, MIC, msg);
        fine(ws);
        sent(ws)
    };
    let view = |ws: &Workspace| format!("{:?}", ws.slot(MIC).unwrap().view().unwrap());
    assert!(view(&ws).contains("Hold to speak"));
    assert!(press(&mut ws, PointerPhase::Down, "right").is_empty());
    assert_eq!(press(&mut ws, PointerPhase::Down, "left"), [(
        "voice".into(),
        serde_json::json!({"start":true,"hold":true})
    )]);
    assert!(press(&mut ws, PointerPhase::Move, "left").is_empty());
    assert_eq!(press(&mut ws, PointerPhase::Up, "left"), [(
        "voice".into(),
        serde_json::json!({"release":true})
    )]);
    hears(
        &mut ws,
        MIC,
        r#"{"reply":"voice","action":"start","ok":true}"#,
    );
    let mut now = json(&voice());
    now["owner"] = MIC.into();
    now["held"] = true.into();
    now["state"] = "hearing".into();
    ws.set_host("voice", data(&now));
    assert!(view(&ws).contains("Release to send text"));
    assert!(ws.slot(ANSWERS).is_none());
    ws.send(
        TALK,
        TALK,
        Data::map([("msg", "draft".into()), ("value", "Keep me".into())]),
    );
    ws.take_outbox();
    let out = hears(
        &mut ws,
        MIC,
        r#"{"reply":"voice","held":true,"said":"Stop!"}"#,
    );
    let (_, start) = out
        .iter()
        .find(|(_, msg)| msg.get("start").is_some())
        .unwrap();
    assert!(!start.to_string().contains("a few short sentences"));
    let state = ws.slot(TALK).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("draft"), Some(&"Keep me".into()));
    assert_eq!(
        state.get("waiting").unwrap().get("prompt"),
        Some(&"Stop!".into())
    );
}

#[test]
fn stop_said_alone_is_no_message() {
    let (_dir, mut ws) = talking();
    on(&mut ws);
    let out = hears(&mut ws, MIC, r#"{ "reply": "voice", "said": "Stop!" }"#);
    assert_eq!(out, [("voice".into(), serde_json::json!({ "hush": true }))]);
}

#[test]
fn only_the_answers_that_come_after_are_read_each_as_it_grows() {
    let source = r#"
local answers = use "voice-answers"
return mod {
	init = function() return { said = {} } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.say then
			table.insert(state.said, `{msg.say}:{msg.text}:{tostring(msg.done)}`)
		end
		return state
	end,
	view = function() return answers { id = "a", chat = "c" } end,
}
"#;
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", source);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = fs::read_to_string(
        root.join("examples/plugins/voice/voice-chat/components/voice-answers.luau"),
    );
    write(dir.path(), "components/voice-answers.luau", &text.unwrap());
    let mut ws = Workspace::open(dir.path(), false);
    fine(&ws);
    let mut rows = |rows: &str| {
        let json = format!(r#"{{ "chats": [{{ "id": "c", "view": {{ "rows": [{rows}] }} }}] }}"#);
        ws.set_host("chat", data(&serde_json::from_str(&json).unwrap()));
        fine(&ws);
    };
    let old = r#"{ "type": "answer", "key": "e1", "text": "Before." }"#;
    let asked = r#"{ "type": "user", "key": "e2", "text": "And now?" }"#;
    rows(old);
    rows(&format!(
        r#"{old}, {asked}, {{ "type": "answer", "key": "e3", "text": "One.", "streaming": true }}"#
    ));
    rows(&format!(
        r#"{old}, {asked}, {{ "type": "answer", "key": "e3", "text": "One. Two.", "streaming": true }}"#
    ));
    let done =
        format!(r#"{old}, {asked}, {{ "type": "answer", "key": "e3", "text": "One. Two." }}"#);
    rows(&done);
    rows(&done);
    rows(&format!(r#"{done}, {asked}"#));
    rows(&format!(
        r#"{done}, {asked}, {{ "type": "answer", "key": "e5", "text": "Three." }}"#
    ));
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let said = json(state.get("said").unwrap());
    assert_eq!(
        said,
        serde_json::json!([
            "e3:One.:false",
            "e3:One. Two.:false",
            "e3:One. Two.:true",
            "e5:Three.:true",
        ])
    );
}

#[test]
fn what_is_read_comes_from_the_mic_that_started_it() {
    let (_dir, mut ws) = talking();
    assert!(ws.slot(ANSWERS).is_none(), "it hears the chats while off");
    on(&mut ws);
    assert!(ws.slot(ANSWERS).is_some());
    ws.send(
        ANSWERS,
        MIC,
        data(&serde_json::json!({ "say": "e1", "text": "Hi.", "done": true })),
    );
    let out = sent(&mut ws);
    assert_eq!(
        out[0].1,
        serde_json::json!({ "say": "e1", "text": "Hi.", "done": true })
    );
}

#[test]
fn a_conversation_in_another_window_leaves_this_ones_mic_as_it_was() {
    let (_dir, mut ws) = talking();
    ws.set_window(crate::WindowState {
        id: Some(1),
        ..crate::WindowState::default()
    });
    let mut now = json(&voice());
    now["state"] = "listening".into();
    now["owner"] = MIC.into();
    let mut lit = |window: u64| {
        now["window"] = window.into();
        ws.set_host("voice", data(&now));
        fine(&ws);
        let mic = format!("{:?}", ws.slot(MIC).unwrap().view().unwrap());
        let chat = format!("{:?}", ws.slot(TALK).unwrap().view().unwrap());
        let (on, told) = (
            mic.contains("voice-mic-icon"),
            chat.contains("Listening. Talk"),
        );
        assert_eq!(on, told);
        on
    };
    assert!(!lit(2));
    assert!(lit(1));
}

#[test]
fn files_stay_with_the_words_typed_beside_them() {
    let (_dir, mut ws) = talking();
    on(&mut ws);
    let files = |ws: &Workspace| {
        let state = ws.slot(TALK).unwrap().state().unwrap().unwrap();
        let sent = state.get("waiting").unwrap().get("files").cloned();
        (json(state.get("files").unwrap()), json(&sent.unwrap()))
    };
    let typed = Data::map([("msg", "draft".into()), ("value", "half a thought".into())]);
    ws.send(TALK, TALK, typed);
    let dropped = serde_json::json!({ "drop": true, "paths": ["/tmp/a.png"] });
    ws.send(TALK, TALK, data(&dropped));
    hears(&mut ws, MIC, r#"{ "reply": "voice", "said": "Hello" }"#);
    let (kept, sent) = files(&ws);
    assert_eq!(kept, serde_json::json!(["/tmp/a.png"]));
    assert_ne!(sent, kept);
    // With nothing typed, they are what is talked about.
    let (_dir, mut ws) = talking();
    on(&mut ws);
    ws.send(TALK, TALK, data(&dropped));
    hears(
        &mut ws,
        MIC,
        r#"{ "reply": "voice", "said": "What is this?" }"#,
    );
    let (kept, sent) = files(&ws);
    assert_ne!(sent, kept);
    assert_eq!(sent, serde_json::json!(["/tmp/a.png"]));
}

#[test]
fn a_server_is_added_from_the_settings_page_and_listed_there() {
    const PAGE: &str = "voice-settings";
    let (_dir, mut ws) = talking();
    let page = |ws: &mut Workspace| format!("{:?}", ws.slot(PAGE).unwrap().view().unwrap());
    assert!(page(&mut ws).contains("Find on This Computer"));
    ws.take_outbox();
    let typed = |ws: &mut Workspace, field: &str, value: &str| {
        let msg = serde_json::json!({ "typed": field, "value": value });
        ws.send(PAGE, PAGE, data(&msg));
        fine(ws);
    };
    let add = |ws: &mut Workspace| {
        ws.send(PAGE, PAGE, Data::map([("add", true.into())]));
        sent(ws)
    };
    let ended = |ws: &mut Workspace, address: &str, ok: bool| {
        let msg =
            serde_json::json!({ "reply": "voice", "action": "server", "add": address, "ok": ok });
        ws.send("provider:voice", PAGE, data(&msg));
        fine(ws);
    };
    let asked = |address: &str, key: Option<&str>| {
        let mut server = serde_json::json!({ "add": address });
        if let Some(key) = key {
            server["key_env"] = key.into();
        }
        [("voice".to_owned(), serde_json::json!({ "server": server }))]
    };
    let fields = |ws: &Workspace| {
        let state = ws.slot(PAGE).unwrap().state().unwrap().unwrap();
        let text = |key| state.get(key).unwrap().as_str().unwrap().to_owned();
        (text("address"), text("key"))
    };
    let holds = |address: &str, key: &str| (address.to_owned(), key.to_owned());
    assert_eq!(add(&mut ws), []);
    typed(&mut ws, "address", "https://gpu");
    typed(&mut ws, "key", "VOICE_GPU");
    assert_eq!(add(&mut ws), asked("https://gpu", Some("VOICE_GPU")));

    // Nothing is sent by Enter while a look is under way.
    let add_msg = format!("{:?}", Data::map([("add", true.into())]));
    let submits = |ws: &mut Workspace| page(ws).contains(&add_msg);
    assert!(submits(&mut ws));
    let mut now = json(&voice());
    now["finding"] = true.into();
    ws.set_host("voice", data(&now));
    assert!(!submits(&mut ws));

    now["finding"] = false.into();
    now["servers"] = serde_json::json!([
        { "address": "https://gpu/v1", "hears": ["voxtral-mini"], "reads": [] }
    ]);
    ws.set_host("voice", data(&now));
    fine(&ws);
    let shown = page(&mut ws);
    assert!(shown.contains("Hears with voxtral-mini"), "{shown}");
    ended(&mut ws, "https://gpu", true);
    assert_eq!(fields(&ws), holds("", ""));

    // One that failed stays, but its key goes to no other address.
    typed(&mut ws, "address", "https://a");
    typed(&mut ws, "key", "VOICE_A");
    add(&mut ws);
    ended(&mut ws, "https://a", false);
    assert_eq!(fields(&ws), holds("https://a", "VOICE_A"));
    typed(&mut ws, "address", "https://b");
    assert_eq!(add(&mut ws), asked("https://b", None));
    // Typed while that one is still asked, the next outlives its end.
    typed(&mut ws, "address", "https://c");
    typed(&mut ws, "key", "VOICE_C");
    ended(&mut ws, "https://b", true);
    assert_eq!(fields(&ws), holds("https://c", "VOICE_C"));
}
