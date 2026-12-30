//! Which conversation a model's deletion ends, and what was picked before
//! the settings named the recognizers.

use super::*;

#[test]
fn deleting_a_model_ends_only_the_conversation_that_uses_it() {
    let mut rig = Rig::new();
    crate::local::tests::stand_in(&rig.talk.store, "fr-de");
    crate::local::tests::stand_in(&rig.talk.store, "en-ru-uk");
    rig.tell("voice-settings", json!({ "refresh": true }));
    let picked = json!({ "use": { "listen": "tiny", "hears": "fr" } });
    rig.tell("voice-settings", picked);
    rig.tell(CHAT, json!({ "start": true, "hold": true }));
    assert!(rig.open(), "{:?}", rig.told);
    let remove = |language: &str| json!({ "remove": { "listen": "tiny", "language": language } });
    // One it cannot delete, and one it does not use.
    rig.tell("voice-settings", remove("ja"));
    assert!(rig.state["error"].is_string());
    rig.tell("voice-settings", remove("en"));
    assert!(rig.state["error"].is_null());
    assert!(rig.open());
    // German is in the same files.
    rig.tell("voice-settings", remove("de"));
    assert!(!rig.open());
    assert_eq!(rig.told.last().unwrap()["ended"], true);
}

/// A user's own copy of the settings from before they named Parakeet.
#[test]
fn parakeet_picked_before_the_settings_named_it_is_still_there() {
    let mut rig = Rig::new();
    let settings = json!({
        "managers": ["voice-settings"],
        "engines": { "mine": { "kind": "command", "command": ["stt", "{file}"] } },
        "voices": { "local": { "kind": "local" } },
    });
    let old = Handle::new(
        "voice",
        rig.folder.path(),
        from_json(&settings).unwrap(),
        Arc::new(|_| {}),
    );
    // Left out of the settings, it is not offered to who never picked it.
    rig.talk.read_engines(&old);
    assert!(rig.talk.engines.here().is_none());

    rig.talk.choices.listen = Some(LOCAL.into());
    rig.talk.read_engines(&old);
    assert_eq!(rig.talk.listen(), LOCAL);
    let engine = rig.talk.engines.named(LOCAL).unwrap();
    let shown = engine.publish(None);
    assert_eq!(shown["kind"], "parakeet");
    assert_eq!(shown["model"]["state"], "missing");
}
