use {
    crate::Edits,
    moonframe_providers::{Event, native::Handle},
    serde_json::{Value, json},
    std::sync::{Arc, Mutex},
};

/// An edit whose `files` is the bin, and a host that keeps what it sends.
fn rig() -> (Edits, Handle, Arc<Mutex<Vec<Event>>>) {
    let mut edits = Edits::default();
    edits.files = moonframe_providers::Mods::from_settings(
        &moonframe_core::Data::map([(
            "files".to_owned(),
            moonframe_core::Data::List(vec!["bin".into()]),
        )]),
        "files",
    );
    let events: Arc<Mutex<Vec<Event>>> = Arc::default();
    let sink = Arc::clone(&events);
    let host = Handle::new(
        "edit",
        &std::env::temp_dir(),
        moonframe_core::Data::Nil,
        Arc::new(move |event| sink.lock().unwrap().push(event)),
    );
    (edits, host, events)
}

/// The token last sent to `to`, for a panel of `kind`.
fn sent(events: &Mutex<Vec<Event>>, to: &str, kind: &str) -> Option<String> {
    events
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Sent { to: whom, msg, .. } if whom == to => {
                let msg = moonframe_providers::to_json(msg);
                (msg["panel"] == kind).then(|| msg["token"].as_str().unwrap().to_owned())
            },
            _ => None,
        })
}

#[test]
fn a_file_comes_only_with_its_panels_token_once() {
    let (mut edits, host, events) = rig();
    edits.ask_panel(&host, "bin", "open").unwrap();
    let token = sent(&events, "bin", "open").unwrap();
    assert_eq!(token.len(), 32);
    // A guess spends the panel: the right token after it is too late.
    let guess = json!({ "open": "/x/y.json", "token": "0".repeat(32) });
    assert!(edits.allowed("bin", &guess).unwrap_err().contains("token"));
    let late = json!({ "open": "/x/y.json", "token": token });
    assert!(edits.allowed("bin", &late).is_err());
    // A fresh panel's token lets one file through, for its kind only.
    edits.ask_panel(&host, "bin", "save").unwrap();
    let token = sent(&events, "bin", "save").unwrap();
    let open: Value = json!({ "open": "/x/y.json", "token": token });
    assert!(edits.allowed("bin", &open).is_err());
    edits.ask_panel(&host, "bin", "save").unwrap();
    let token = sent(&events, "bin", "save").unwrap();
    let save = json!({ "save": "/x/y.json", "token": token });
    assert!(edits.allowed("bin", &save).is_ok());
    assert!(edits.allowed("bin", &save).is_err());
}

#[test]
fn only_a_files_mod_gets_a_token() {
    let (mut edits, host, events) = rig();
    assert!(edits.ask_panel(&host, "timeline", "open").is_err());
    assert!(edits.ask_panel(&host, "bin", "import").is_err());
    assert!(events.lock().unwrap().is_empty());
    // Tokens differ each time.
    edits.ask_panel(&host, "bin", "open").unwrap();
    let first = sent(&events, "bin", "open").unwrap();
    edits.ask_panel(&host, "bin", "open").unwrap();
    assert_ne!(sent(&events, "bin", "open").unwrap(), first);
}
