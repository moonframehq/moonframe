use {
    super::*,
    moonframe_providers::Event,
    std::sync::{Arc, Mutex},
};

#[test]
fn a_mod_not_among_the_readers_is_told_nothing() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let settings = from_json(&json!({ "readers": ["agents"] })).unwrap();
    let host = Handle::new("runs", std::path::Path::new("."), settings, events);
    let mut runs = Runs {
        readers: Mods::from_settings(host.settings(), "readers"),
        inbox: None,
    };
    runs.receive(
        &host,
        "window-1",
        from_json(&json!({ "look": true })).unwrap(),
    );
    let seen = seen.lock().unwrap();
    let [Event::Sent { to, msg, .. }] = &seen[..] else {
        panic!("it answers once");
    };
    assert_eq!(to, "window-1");
    let said = to_json(msg);
    assert!(said["runs"]["error"].is_string() && said["runs"].get("board").is_none());
}

#[test]
fn long_text_goes_in_parts_between_letters() {
    let text = "é".repeat(PART);
    let parts = parts(&text);
    assert!(parts.len() > 1 && parts.iter().all(|part| part.len() <= PART));
    assert_eq!(parts.concat(), text);
}
