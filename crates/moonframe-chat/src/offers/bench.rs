//! What sharing each agent's pickers adds to a publish of `app.chat`, which
//! goes out on every change of a chat as it streams.

use {
    super::*,
    crate::{
        Phase,
        keep::{DEFAULT, MOST},
        room::tests::busy,
        tests::{host, published},
    },
    moonframe_providers::Native,
    std::time::{Duration, Instant},
};

/// `count` agents, each with as many models as OpenCode lists, an effort and
/// modes: every agent so is more than a computer has, an upper bound.
fn offers(count: usize) -> Vec<Offer> {
    let select = |id: &str, category: &str, count: usize| {
        let choices: Vec<Value> = (0..count)
            .map(|n| {
                json!({ "id": format!("{id}-{n}"), "name": format!("Choice {n}"),
                "description": "For complex work and everyday tasks" })
            })
            .collect();
        json!({ "id": id, "name": id, "category": category,
            "kind": { "type": "select", "choices": choices, "current": format!("{id}-0") } })
    };
    let agents: Vec<Value> = Agent::ALL
        .iter()
        .take(count)
        .map(|agent| {
            let modes: Vec<Value> = (0..7)
                .map(|n| json!({ "id": format!("mode-{n}"), "name": format!("Mode {n}") }))
                .collect();
            json!({
                "agent": agent.name(),
                "modes": { "available": modes, "current": "mode-0" },
                "options": [select("model", "model", 32), select("effort", "thought_level", 6)],
            })
        })
        .collect();
    parse(&json!({ "agents": agents }).to_string())
}

fn per_publish(chats: &mut Chats, host: &moonframe_providers::Handle, rounds: u32) -> Duration {
    let started = Instant::now();
    for _ in 0..rounds {
        lock(&chats.state).dirty = true;
        chats.tick(host);
    }
    started.elapsed() / rounds
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat publish_cost -- --ignored --nocapture"]
fn publish_cost() {
    let dir = tempfile::tempdir().unwrap();
    let options = json!({ "starters": ["chat"], "cwd": dir.path() });
    let (host, seen) = host(&options.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    let rounds = 500;
    // Warm up, then each way back to back.
    per_publish(&mut chats, &host, rounds);
    let without = per_publish(&mut chats, &host, rounds);
    println!("publish without pickers: {without:?}");
    for count in [2, Agent::ALL.len()] {
        let offers = offers(count);
        let started = Instant::now();
        let shared = moonframe_providers::from_json(&controls(&offers)).unwrap();
        let prepared = started.elapsed();
        lock(&chats.state).controls = shared;
        let with = per_publish(&mut chats, &host, rounds);
        println!("{count} agents: prepared once per change in {prepared:?}, publish {with:?}");
    }
    assert!(published(&seen)["controls"]["claude"]["model"].is_object());
}

/// Four long chats, the last one streaming, with `shown` of them in a view:
/// each publish shares those whole.
fn long_chats(chats: &mut Chats, host: &moonframe_providers::Handle, shown: usize) -> Duration {
    use herdr_chat_protocol::{Change, Entry, EntryId, EntryKind, Transcript};
    let mut transcript = Transcript::new("claude");
    for at in 0..160 {
        let entry = Entry {
            id: EntryId(at),
            kind: EntryKind::Agent {
                text: "An answer of a few lines, with `code` in it. ".repeat(20),
            },
        };
        transcript.apply(&Change::Push { entry }).unwrap();
    }
    let ids: Vec<String> = {
        let mut state = lock(&chats.state);
        for chat in &mut state.chats {
            chat.transcript = Some(transcript.clone());
        }
        state.chats.iter().map(|chat| chat.id.clone()).collect()
    };
    for id in &ids[..shown] {
        let focus = moonframe_providers::from_json(&json!({ "focus": id })).unwrap();
        chats.receive(host, "chat", focus);
    }
    per_publish(chats, host, 100);
    per_publish(chats, host, 300)
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat shown_cost -- --ignored --nocapture"]
fn shown_cost() {
    for shown in 1..=4 {
        let dir = tempfile::tempdir().unwrap();
        let options = json!({ "starters": ["chat"], "cwd": dir.path(), "program": "/nowhere/x" });
        let (host, _seen) = host(&options.to_string(), dir.path());
        let mut chats = Chats::default();
        chats.isolated = true;
        chats.start(&host).unwrap();
        for _ in 0..4 {
            let start = moonframe_providers::from_json(&json!({ "start": "claude" })).unwrap();
            chats.receive(&host, "chat", start);
        }
        lock(&chats.state).shown = Default::default();
        let took = long_chats(&mut chats, &host, shown);
        println!("{shown} of 4 long chats shown: publish {took:?}");
    }
}

/// What an app that remembers more chats (`keep`) pays at each publish.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat kept_cost -- --ignored --nocapture"]
fn kept_cost() {
    let kept = [DEFAULT, 100, MOST].into_iter();
    for (keep, history) in kept.flat_map(|keep| [(keep, false), (keep, true)]) {
        let dir = tempfile::tempdir().unwrap();
        let options = json!({
            "starters": ["chat"], "cwd": dir.path(), "keep": keep, "history": history,
            "store": dir.path().join("chats.json"),
        });
        let (host, seen) = host(&options.to_string(), dir.path());
        let mut chats = Chats::default();
        chats.isolated = true;
        chats.start(&host).unwrap();
        for turns in [0, 5] {
            lock(&chats.state).chats = (0..keep).map(|id| busy(id, turns, Phase::Live)).collect();
            per_publish(&mut chats, &host, 200);
            let cost = per_publish(&mut chats, &host, 200);
            println!("{keep} chats of {turns} turns, history {history}: publish {cost:?}");
        }
        assert_eq!(published(&seen)["chats"].as_array().unwrap().len(), keep);
    }
}
