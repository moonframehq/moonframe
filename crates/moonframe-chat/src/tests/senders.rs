//! Which mods the provider obeys, and in what.
use super::*;

#[test]
fn a_keeper_only_says_what_is_kept_and_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["shell"], "keepers": ["settings-chats"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    let page = "settings-chats/chat-settings#page";
    let hide = r#"{ "hide_examples": true, "id": "h" }"#;
    chats.receive(&host, page, message(hide));
    chats.receive(&host, "window-1", message(hide));
    // What it may send lets nothing else in the same message through.
    for other in [
        r#"{ "start": "claude", "keep_chats": {}, "id": "s" }"#,
        r#"{ "focus": "7", "hide_examples": true, "id": "f" }"#,
        r#"{ "close": "7", "id": "c" }"#,
        r#"{ "search": "bank", "id": "q" }"#,
    ] {
        chats.receive(&host, page, message(other));
    }
    let ok: Vec<bool> = (replies(&seen).iter())
        .map(|reply| reply["ok"] == true)
        .collect();
    assert_eq!(ok, [true, false, false, false, false, false]);
    assert_eq!(lock(&chats.state).shown.rank("7"), None);
}

#[test]
fn a_new_chat_from_any_app_is_the_pages_to_set_and_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{ "starters": ["shell"], "keepers": ["settings-general"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;
    let (mut first, host, seen) = chats(dir.path(), settings);
    let on = r#"{ "menu_bar": true, "id": "m" }"#;
    first.receive(&host, "window-1", message(on));
    assert_eq!(replies(&seen)[0]["ok"], false);
    assert!(!lock(&first.state).quick.menu_bar);
    first.receive(&host, "settings-general", message(on));
    assert_eq!(replies(&seen)[1]["ok"], true);
    let keys = r#"{ "new_chat_keys": "ctrl-alt-space", "id": "k" }"#;
    first.receive(&host, "settings-general", message(keys));
    let refused = r#"{ "new_chat_keys": "cmd-c", "id": "r" }"#;
    first.receive(&host, "settings-general", message(refused));
    assert_eq!(replies(&seen)[3]["ok"], false);
    assert_eq!(published(&seen)["menu_bar"], true);
    assert_eq!(published(&seen)["new_chat_keys"], "ctrl-alt-space");
    drop(first);
    // And at the next launch.
    let (again, ..) = chats(dir.path(), settings);
    let state = lock(&again.state);
    assert!(state.quick.menu_bar);
    assert_eq!(state.quick.keys.as_deref(), Some("ctrl-alt-space"));
}

#[test]
fn only_starters_drive_chats() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(
        dir.path(),
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#,
    );
    chats.receive(
        &host,
        "other",
        message(r#"{ "start": "claude", "id": "a" }"#),
    );
    let answer = &replies(&seen)[0];
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["reply"], "a");
    assert!(answer["error"].as_str().unwrap().contains("starters"));
    // Nor may it show a chat: the chats shown are shared whole.
    chats.receive(&host, "other", message(r#"{ "focus": "7", "id": "f" }"#));
    assert_eq!(replies(&seen)[1]["ok"], false);
    assert_eq!(lock(&chats.state).shown.rank("7"), None);
    chats.receive(&host, "chat", message(r#"{ "focus": "7" }"#));
    assert!(lock(&chats.state).shown.rank("7").is_some());
    // A starter gets a chat, which fails without the program.
    chats.receive(
        &host,
        "chat/composer#main",
        message(r#"{ "start": "claude" }"#),
    );
    let answer = &replies(&seen)[2];
    assert_eq!(answer["ok"], true, "{answer}");
    let shared = published(&seen);
    assert_eq!(shared["available"], false);
    assert_eq!(shared["chats"][0]["owner"], "chat");
    assert_eq!(shared["chats"][0]["status"], "failed");
    // Another mod's chat is not its to close.
    let id = answer["chat"].as_str().unwrap().to_owned();
    chats.receive(
        &host,
        "other",
        message(&format!(r#"{{ "close": "{id}" }}"#)),
    );
    assert_eq!(published(&seen)["chats"].as_array().unwrap().len(), 1);
    chats.receive(&host, "chat", message(&format!(r#"{{ "close": "{id}" }}"#)));
    assert_eq!(published(&seen)["chats"].as_array().unwrap().len(), 0);
}
