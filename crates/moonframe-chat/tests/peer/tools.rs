//! The user's MCP servers picked for a chat are saved as its start answers,
//! which its first prompt waits for: for a chat started ahead too.
use {
    super::*,
    moonframe_providers::mcp::{Picks, offer_pick},
};

pub(super) fn are_saved_before_a_start_answers(app: &mut App) {
    let saved: Arc<Mutex<Vec<(String, Picks)>>> = Arc::default();
    let into = Arc::clone(&saved);
    offer_pick(Box::new(move |window, picks| {
        if picks.contains_key("broken") {
            return Err("the disk is full".to_owned());
        }
        // An answer that did not wait would be there first.
        thread::sleep(Duration::from_millis(50));
        let mut saved = into.lock().unwrap();
        saved.push((window.to_owned(), picks.clone()));
        Ok(())
    }));
    let mut start = |ahead: bool, servers: Value| {
        app.seen.lock().unwrap().clear();
        let cwd = "user:mods/window-*";
        if ahead {
            app.send(&json!({ "warm": "claude", "cwd": cwd }));
        }
        app.send(&json!({ "start": "claude", "cwd": cwd, "servers": servers, "id": "s" }));
        let started = app.answer("start");
        if started["ok"] == true {
            app.send(&json!({ "close": started["chat"] }));
            assert_eq!(app.answer("close")["ok"], true);
        }
        started
    };
    for ahead in [false, true] {
        let started = start(ahead, json!({ "linear": false }));
        assert_eq!(started["ok"], true, "{started}");
        let (window, picks) = saved.lock().unwrap().pop().unwrap();
        assert!(started["cwd"].as_str().unwrap().ends_with(&window));
        assert_eq!(picks.get("linear"), Some(&false));
    }
    // With none picked, what the last chat of that name had still goes.
    assert_eq!(start(false, Value::Null)["ok"], true);
    assert!(saved.lock().unwrap().pop().unwrap().1.is_empty());
    // One whose picks can't be kept does not start without them.
    let failed = start(false, json!({ "broken": false }));
    assert_eq!(failed["ok"], false, "{failed}");
    assert!(failed["error"].as_str().unwrap().contains("disk is full"));
    app.counts(0, 0);
}
