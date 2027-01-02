//! Two plugins of different authors (`examples/plugins/cups` and `day-log`)
//! in one app, over launches: one publishes, the other follows.

#![allow(clippy::unwrap_used)]

use {
    super::{tests::Rig, *},
    moonframe_core::{Roots, Workspace},
    moonframe_providers::Event as Said,
    std::time::{Duration, Instant},
};

/// The starter app with `plugins` on, over a user folder in `folder`.
fn launch(folder: &Path, plugins: &[&str]) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packages = plugins
        .iter()
        .map(|plugin| root.join("examples/plugins").join(plugin));
    let roots = Roots::with_packages(root.join("app"), packages, Some(folder.join("user")));
    let mut ws = Workspace::open(roots, false);
    ws.set_host("clock", Data::map([("day", Data::Integer(20_000))]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

/// Carries messages between the app and the provider until `done`.
fn until(ws: &mut Workspace, rig: &mut Rig, done: impl Fn(&Workspace) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        for (to, from, message) in ws.take_outbox() {
            if to == "events" {
                rig.events.receive(&rig.host, &from, message);
            }
        }
        if done(ws) {
            return;
        }
        let left = end.saturating_duration_since(Instant::now());
        if let Said::Sent { to, msg, .. } = rig.heard.recv_timeout(left).unwrap() {
            ws.send("provider:events", &to, msg);
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        }
    }
}

fn state(ws: &Workspace, plugin: &str, key: &str) -> Value {
    let state = ws.slot(plugin).unwrap().state().unwrap().unwrap();
    state.get(key).map_or(Value::Null, to_json)
}

/// Whether every cup is on disk, so Cups keeps none (an empty Luau table is
/// an empty map).
fn kept(ws: &Workspace) -> bool {
    state(ws, "cups", "waiting") == json!({})
}

#[test]
fn one_plugin_follows_what_another_publishes_over_launches() {
    let folder = tempfile::tempdir().unwrap();
    {
        let mut rig = Rig::new(folder.path());
        let mut ws = launch(folder.path(), &["cups"]);
        ws.send("cups", "cups", "add".into());
        assert!(!kept(&ws));
        until(&mut ws, &mut rig, kept);
        assert_eq!(state(&ws, "cups", "count"), 1);
    }
    // The other one is turned on later, and hears of it too.
    let mut rig = Rig::new(folder.path());
    let mut ws = launch(folder.path(), &["cups", "day-log"]);
    until(&mut ws, &mut rig, |ws| state(ws, "day-log", "last") == 1);
    assert_eq!(state(&ws, "day-log", "lines"), json!(["Cup 1, says cups"]));
    // This workspace saves nothing, so Cups counts from 1 again: the stream
    // knows that cup's key and adds nothing. The next one is new.
    for _ in 0..2 {
        ws.send("cups", "cups", "add".into());
    }
    until(&mut ws, &mut rig, |ws| {
        kept(ws) && state(ws, "day-log", "last") == 2
    });
    assert_eq!(
        state(&ws, "day-log", "lines"),
        json!(["Cup 2, says cups", "Cup 1, says cups"])
    );
}
