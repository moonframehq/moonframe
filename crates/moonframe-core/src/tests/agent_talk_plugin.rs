//! Simple's Agent Talk plugin (`examples/plugins/agent-talk`): when it has the
//! agents' logs read, and that nothing they said is saved.
use {
    super::plugin_packages::{Opened, data, host, sent, simple, state, tell},
    crate::SHELL,
    serde_json::json,
};

/// The plugin as Simple's activity bar shows it.
const PLUGIN: &str = "agent-talk#shown";
const RUNS: &str = "provider:runs";

/// Simple with the plugin open.
fn opened() -> Opened {
    let (user, mut ws) = simple("agent-talk");
    host(&mut ws, "runs", json!({ "available": true }));
    ws.send(SHELL, SHELL, data(json!({ "activity": "agent-talk" })));
    (user, ws)
}

#[test]
fn the_logs_are_read_only_once_the_list_is_drawn() {
    let (_user, mut ws) = opened();
    assert_eq!(sent(&mut ws, "runs"), []);
    tell(&mut ws, PLUGIN, PLUGIN, json!({ "look": "first" }));
    let look = data(json!({ "look": true, "talk": true }));
    assert_eq!(sent(&mut ws, "runs"), [look]);
}

#[test]
fn only_the_app_the_shell_shows_is_answered() {
    let settings =
        include_str!("../../../../examples/plugins/agent-talk/providers/runs/provider.toml");
    let readers = settings.lines().find(|line| line.starts_with("readers"));
    let listed = format!("\"{PLUGIN}\"");
    assert!(readers.unwrap().contains(&listed));
}

#[test]
fn the_filters_are_saved_and_the_words_are_not() {
    let (_user, mut ws) = opened();
    let said = json!({ "runs": { "talk": ["{\"text\":\"Fix the leak\"}"], "messages": 1 } });
    tell(&mut ws, RUNS, PLUGIN, said);
    tell(&mut ws, PLUGIN, PLUGIN, json!({ "hidden": ["own"] }));
    assert_eq!(state(&ws, PLUGIN, "hidden"), Some(data(json!(["own"]))));
    let all = ws.slot(PLUGIN).unwrap().state().unwrap().unwrap();
    assert!(!format!("{all:?}").contains("leak"), "{all:?}");
}
