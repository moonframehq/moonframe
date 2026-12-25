use {
    crate::{
        Chats, Phase, lock,
        tests::{host, published},
    },
    herdr_chat_protocol::Transcript,
    moonframe_providers::{Native as _, from_json},
    serde_json::json,
};

/// What a mod that may only list the chats needs: whether one waits for the
/// user, and which mods are such ones.
#[test]
fn a_chat_says_that_it_waits_and_the_app_which_mods_only_list_chats() {
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "starters": ["chat"],
        "store": dir.path().join("chats.json").display().to_string(),
        "program": "/nowhere/herdr-acp",
        "list_only": ["window-*"],
    });
    let (host, seen) = host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    let start = from_json(&json!({ "start": "claude" })).unwrap();
    chats.receive(&host, "chat", start);
    let mut transcript = Transcript::new("Claude");
    transcript.permissions = serde_json::from_value(json!([
        { "id": 1, "title": "Run ls", "options": [] }
    ]))
    .unwrap();
    // One that ended no longer waits, whatever it asked last.
    for (phase, waiting) in [(Phase::Live, true), (Phase::Ended(String::new()), false)] {
        {
            let mut state = lock(&chats.state);
            state.chats[0].transcript = Some(transcript.clone());
            state.chats[0].phase = phase;
            state.dirty = true;
        }
        chats.publish(&host);
        let shared = published(&seen);
        assert_eq!(shared["chats"][0]["waiting"], waiting);
        let asks = if waiting {
            json!("permission")
        } else {
            json!(null)
        };
        assert_eq!(shared["chats"][0]["asks"], asks);
        assert_eq!(shared["list_only_mods"], json!(["window-*"]));
    }
}

/// A question with choices is told apart from a request to act, and neither
/// says what was asked.
#[test]
fn a_chat_says_what_kind_of_thing_it_asks() {
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "starters": ["chat"],
        "store": dir.path().join("chats.json").display().to_string(),
        "program": "/nowhere/herdr-acp",
    });
    let (host, seen) = host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    let start = from_json(&json!({ "start": "claude" })).unwrap();
    chats.receive(&host, "chat", start);
    let mut transcript = Transcript::new("Claude");
    transcript.permissions = serde_json::from_value(json!([{
        "id": 1, "title": "Stay in Porto?", "options": [],
        "question": { "text": "Stay in Porto?", "options": [{ "label": "Yes" }] }
    }]))
    .unwrap();
    {
        let mut state = lock(&chats.state);
        state.chats[0].transcript = Some(transcript);
        state.chats[0].phase = Phase::Live;
        state.dirty = true;
    }
    chats.publish(&host);
    assert_eq!(published(&seen)["chats"][0]["asks"], "question");
}
