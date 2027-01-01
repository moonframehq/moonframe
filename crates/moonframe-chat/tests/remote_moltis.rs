//! Opt-in Simple native provider integration, in fresh Linux namespaces.
//! Set MOONFRAME_TEST_MOLTIS_ACP and MOONFRAME_TEST_OLD_ACP to absolute
//! paths to a current helper and a helper predating Moltis. To also run
//! a real external agent with no account, set MOONFRAME_TEST_CODEX to
//! the absolute path to a standalone Codex binary. Run with
//! cargo test -p moonframe-chat --test remote_moltis -- --ignored.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

// keep-sorted start
#[path = "remote_moltis/app.rs"]
mod app;
#[path = "remote_moltis/provider.rs"]
mod provider;
#[path = "remote_moltis/sandbox.rs"]
mod sandbox;
// keep-sorted end

use {
    app::{App, HOST},
    provider::{FIRST, MODEL, Provider, SECOND},
    serde_json::{Value, json},
    std::{fs, path::Path},
};

const CATALOG: &str = "/client/.local/state/herdr/client/endpoints.json";

fn moltis_start(choice: &Value) -> Value {
    json!({"start":"moltis","host":HOST,"cwd":"user:mods/window-*","settings":{"model":choice}})
}

#[test]
#[ignore = "requires two helpers, Linux Bubblewrap, OpenSSH and ca-certificates"]
fn simple_over_ssh() {
    if std::env::current_exe().unwrap() != Path::new("/bundle/bin/moonframe-simple") {
        return sandbox::launch();
    }
    let link = sandbox::Link::start();
    let mut app = App::open();
    let local = app.settings(json!({"op":"snapshot","ticket":"local"}));
    assert_eq!(local["snapshot"]["profile"], "simple", "{local}");
    assert_eq!(local["hosts"][0]["id"], HOST);
    assert_eq!(local["hosts"][0]["target"], "approved");

    // A real local profile with the same labels must not be used as a
    // fallback on a stale selection, old helper, or a lost SSH connection.
    let local_provider = Provider::new();
    let local_choice = save(&mut app, None, &local_provider);
    let remote = json!({"id":HOST,"target":"approved","token":"first"});
    let denied = app.settings(json!({"op":"snapshot","ticket":"unapproved","remote":remote}));
    assert_eq!(denied["event"], "error");
    let grant =
        app.settings(json!({"op":"snapshot","ticket":"first","remote":remote,"authorize":true}));
    assert_eq!(grant["snapshot"]["profile"], "simple", "{grant}");
    assert_eq!(grant["snapshot"]["revision"], 0);
    assert!(grant["snapshot"].get("imports").is_none());
    assert_eq!(
        app.action("look_host", json!({"look_host":HOST}))["ok"],
        true
    );
    let state = app.published("unconfigured remote", |s| s["hosts"][0]["state"] == "ready");
    assert!(state["hosts"][0]["controls"]["moltis"].is_null());

    let provider = Provider::new();
    let choice = save(&mut app, Some(&remote), &provider);
    assert_ne!(choice, local_choice);
    assert_eq!(
        app.action("look_host", json!({"look_host":HOST}))["ok"],
        true
    );
    let state = app.published("updated remote picker", |s| {
        s["hosts"][0]["controls"]["moltis"]["model"]["choices"]
            .as_array()
            .is_some_and(|choices| choices.iter().any(|item| item["id"] == choice))
    });
    let model = &state["hosts"][0]["controls"]["moltis"]["model"];
    assert!(!model.to_string().contains(local_choice.as_str().unwrap()));
    assert_ne!(model["current"], choice);
    assert_eq!(
        app.action("start", moltis_start(&local_choice))["ok"],
        false
    );
    let started = app.action("start", moltis_start(&choice));
    assert_eq!(started["ok"], true, "{started}");
    let id = &started["chat"];
    let live = app.published("selected remote session", |s| {
        let chat = &s["chats"][0];
        chat["status"] == "live"
            && chat["session"].is_string()
            && chat["view"]["model"]["current"] == choice
    });
    let chat = &live["chats"][0];
    assert_eq!(chat["host"]["id"], HOST);
    assert_eq!(chat["host"]["name"], "Remote lab");
    assert_eq!(chat["id"], *id);
    assert!(
        chat["cwd"]
            .as_str()
            .unwrap()
            .starts_with("/home/box/.local/state/moonframe/chats/")
    );
    let session = chat["session"].clone();
    let (release, answer) = provider.answer();
    let prompt = app.action("prompt", json!({"prompt":"Only on remote","chat":id}));
    assert_eq!(prompt["ok"], true, "{prompt}");
    let first = app.published("partial streamed reply", |s| {
        s["chats"][0]["view"]["rows"].to_string().contains(FIRST)
    });
    assert!(!first.to_string().contains(SECOND));

    link.offline(true);
    app.published("lost SSH", |s| s["chats"][0]["status"] == "reconnecting");
    let lost = app.settings(json!({"op":"snapshot","remote":remote,"ticket":"lost"}));
    assert_eq!(lost["code"], "scope", "{lost}");
    local_provider.unused();
    link.offline(false);
    let stale = app.settings(json!({"op":"snapshot","remote":remote,"ticket":"stale"}));
    assert_eq!(stale["code"], "scope", "{stale}");
    let fresh = json!({"id":HOST,"target":"approved","token":"fresh"});
    let restored =
        app.settings(json!({"op":"snapshot","remote":fresh,"ticket":"fresh","authorize":true}));
    assert_eq!(restored["snapshot"]["profile"], "simple", "{restored}");
    assert!(
        restored["snapshot"]["providers"]
            .to_string()
            .contains(choice.as_str().unwrap())
    );
    let again = app.published("reattached", |s| {
        s["chats"][0]["status"] == "live"
            && s["chats"][0]["view"]["rows"].to_string().contains(FIRST)
    });
    assert_eq!(again["chats"][0]["session"], session);
    assert_eq!(again["chats"][0]["host"]["id"], HOST);
    release.send(()).unwrap();
    app.published("continued stream", |s| {
        s["chats"][0]["view"]["rows"].to_string().contains(SECOND)
    });
    release.send(()).unwrap();
    answer.join().unwrap();
    let done = app.published("turn completed", |s| {
        s["chats"][0]["view"]["status"] == "idle"
    });
    assert_eq!(done["chats"][0]["view"]["model"]["current"], choice);
    let enabled = rollback(&mut app, chat, &fresh, &provider, &local_provider);
    assert_eq!(app.action("close", json!({"close":id}))["ok"], true);

    fs::write("/downgrade", "").unwrap();
    let old = app.settings(json!({"op":"snapshot","remote":enabled,"ticket":"old"}));
    assert_eq!(old["code"], "scope", "{old}");
    assert_eq!(
        app.action("look_host", json!({"look_host":HOST}))["ok"],
        true
    );
    app.published("older helper removes remote option", |s| {
        s["hosts"][0]["state"] == "ready" && s["hosts"][0]["controls"]["moltis"].is_null()
    });
    assert_eq!(app.action("start", moltis_start(&choice))["ok"], false);
    fs::remove_file("/downgrade").unwrap();
    let stale = app.settings(json!({"op":"snapshot","ticket":"after-upgrade","remote":enabled}));
    assert_eq!(stale["code"], "scope", "{stale}");
    check_revocation(&mut app);
    assert!(!Path::new("/leaked").exists());
    provider.unused();
    local_provider.unused();
}

fn stop_worker(app: &mut App, cwd: &Path) {
    let pid: u32 = fs::read_to_string(cwd.parent().unwrap().join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(fs::read_link(format!("/proc/{pid}/cwd")).unwrap(), cwd);
    // A rollout affects new processes. Stop only this fixture's remote
    // headless process so resume must run a new one, not reattach.
    assert!(
        std::process::Command::new("/bin/kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success()
    );
    app.published("remote helper stopped", |s| {
        s["chats"][0]["status"] == "ended"
    });
}

fn rollback(
    app: &mut App,
    original: &Value,
    grant: &Value,
    provider: &Provider,
    local: &Provider,
) -> Value {
    let id = &original["id"];
    let choice = &original["view"]["model"]["current"];
    let cwd = Path::new(original["cwd"].as_str().unwrap());
    fs::write("/disabled", "").unwrap();
    let state_file = format!(
        "moltis/simple/{}.json",
        original["session"].as_str().unwrap()
    );
    let history = Path::new("/home/box/.local/state/sheprd/app").join(&state_file);
    let saved = fs::read(&history).unwrap();
    let blocked = app.settings(json!({"op":"snapshot","remote":grant,"ticket":"disabled"}));
    assert_eq!(blocked["code"], "scope", "{blocked}");
    assert!(blocked.get("snapshot").is_none());
    assert_eq!(
        app.action("look_host", json!({"look_host":HOST}))["ok"],
        true
    );
    let inventory = app.published("disabled inventory", |s| {
        s["hosts"][0]["state"] == "ready" && s["hosts"][0]["controls"]["moltis"].is_null()
    });
    assert!(inventory["controls"]["moltis"].is_object());
    assert_eq!(inventory["chats"][0]["status"], "live");
    assert_eq!(inventory["chats"][0]["session"], original["session"]);
    assert_eq!(app.action("start", moltis_start(choice))["ok"], false);
    stop_worker(app, cwd);
    let resume = app.action("resume", json!({"resume":id}));
    assert_eq!(resume["ok"], true, "{resume}");
    // A send made while launch is in flight must fail with that launch
    // and must never be replayed when the host is restored.
    let during = app.action("prompt", json!({"chat":id,"prompt":"Held during launch"}));
    assert_eq!(during["ok"], false, "{during}");
    let state = app.published("disabled worker refuses resume", |s| {
        s["chats"][0]["status"] == "failed"
    });
    let chat = &state["chats"][0];
    assert_eq!(chat["host"]["id"], HOST);
    assert_eq!(chat["session"], original["session"]);
    assert!(chat["view"]["rows"].to_string().contains(FIRST));
    let log = fs::read_to_string(cwd.parent().unwrap().join("log")).unwrap();
    assert!(
        log.contains("SHEPRD_DISABLE_MOLTIS"),
        "wrong cause for failed resume"
    );
    let rejected = app.action(
        "prompt",
        json!({"chat":id,"prompt":"Rejected while paused"}),
    );
    assert_eq!(rejected["ok"], false, "{rejected}");
    provider.unused();
    local.unused();
    if Path::new("/external/codex").is_file() {
        assert!(
            inventory["hosts"][0]["controls"]["codex"].is_object(),
            "{}",
            inventory["hosts"][0]
        );
        external(app);
    } else {
        eprintln!("Set MOONFRAME_TEST_CODEX to also verify an external agent turn.");
    }

    fs::remove_file("/disabled").unwrap();
    // The id on the chat does not authorize a local or default machine
    // while the saved host is missing.
    fs::rename(CATALOG, "/client/removed").unwrap();
    let missing = app.action("resume", json!({"resume":id}));
    assert_eq!(missing["ok"], true, "{missing}");
    app.published("saved host missing", |s| {
        let chat = &s["chats"][0];
        chat["status"] == "failed"
            && chat["error"]
                .as_str()
                .is_some_and(|e| e.contains("no longer"))
    });
    fs::rename("/client/removed", CATALOG).unwrap();
    assert!(
        fs::read(&history).unwrap() == saved,
        "rollback modified the session"
    );
    assert!(
        !Path::new("/client/.local/state/sheprd/app")
            .join(&state_file)
            .exists()
    );
    provider.unused();
    local.unused();

    resume_matching(app, original, grant, provider, local)
}

fn resume_matching(
    app: &mut App,
    original: &Value,
    grant: &Value,
    provider: &Provider,
    local: &Provider,
) -> Value {
    let id = &original["id"];
    let choice = &original["view"]["model"]["current"];
    let expired = app.settings(json!({"op":"snapshot","remote":grant,"ticket":"expired"}));
    assert_eq!(expired["code"], "scope", "{expired}");
    let current = json!({"id":HOST,"target":"approved","token":"enabled"});
    let snapshot =
        app.settings(json!({"op":"snapshot","remote":current,"ticket":"enabled","authorize":true}));
    assert_eq!(snapshot["snapshot"]["profile"], "simple", "{snapshot}");
    let account = &snapshot["snapshot"]["providers"][0];
    assert_eq!(account["endpoint"], provider.url);
    assert!(
        account["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["choice"] == *choice)
    );
    assert_eq!(
        app.action("look_host", json!({"look_host":HOST}))["ok"],
        true
    );
    app.published("Moltis available again", |s| {
        s["hosts"][0]["controls"]["moltis"].is_object()
    });
    let resume = app.action("resume", json!({"resume":id}));
    assert_eq!(resume["ok"], true, "{resume}");
    let live = app.published("resumed on matching remote", |s| {
        let chat = &s["chats"][0];
        chat["status"] == "live"
            && chat["view"]["model"]["current"] == *choice
            && chat["view"]["status"] == "idle"
    });
    let chat = &live["chats"][0];
    for key in ["id", "session", "cwd", "host"] {
        assert_eq!(chat[key], original[key], "{key}");
    }
    assert!(chat["view"]["rows"].to_string().contains(SECOND));
    provider.unused();
    local.unused();
    let reply = provider.resumed();
    let sent = app.action("prompt", json!({"chat":id,"prompt":"After restore"}));
    assert_eq!(sent["ok"], true, "{sent}");
    app.published("answered after restore", |s| {
        s["chats"][0]["view"]["rows"]
            .to_string()
            .contains("Matched history")
    });
    reply.join().unwrap();
    current
}

fn external(app: &mut App) {
    let codex = Provider::new();
    let reply = codex.codex();
    let started = app.action(
        "start",
        json!({"start":"codex","host":HOST,"cwd":"user:mods/window-*"}),
    );
    assert_eq!(started["ok"], true, "{started}");
    let id = &started["chat"];
    let find = |s: &Value, check: fn(&Value) -> bool| {
        s["chats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == *id && c["host"]["id"] == HOST && check(c))
    };
    app.published("Codex running on remote", |s| {
        find(s, |c| c["status"] == "live" && c["session"].is_string())
    });
    let sent = app.action("prompt", json!({"chat":id,"prompt":"Independent agent"}));
    assert_eq!(sent["ok"], true, "{sent}");
    app.published("external answer", |s| {
        find(s, |c| {
            c["view"]["rows"].to_string().contains("External answer")
        })
    });
    reply.join().unwrap();
    assert_eq!(app.action("close", json!({"close":id}))["ok"], true);
    codex.unused();
}

fn check_revocation(app: &mut App) {
    // Only management requests remain. Ask ambient SSH to send the local
    // canary. The pinned settings channel must bypass this option.
    fs::write("/client/forward", "SendEnv OPENAI_API_KEY SHEPRD_PROVIDER_PROFILE\nSetEnv OPENAI_API_KEY=synthetic-local-only\n").unwrap();
    let approve = |app: &mut App, token: &str| {
        let remote = json!({"id":HOST,"target":"approved","token":token});
        let snapshot =
            app.settings(json!({"op":"snapshot","ticket":token,"remote":remote,"authorize":true}));
        assert_eq!(snapshot["snapshot"]["profile"], "simple", "{snapshot}");
        remote
    };
    let page = approve(app, "page");
    let wrong = json!({"id":HOST,"target":"other","token":"page"});
    let rejected = app.settings(json!({"op":"snapshot","ticket":"wrong","remote":wrong}));
    assert_eq!(rejected["event"], "error");
    let current = app.settings(json!({"op":"snapshot","ticket":"before-close","remote":page}));
    assert_eq!(current["snapshot"]["profile"], "simple", "{current}");
    app.send_settings(json!({"op":"close","ticket":"close","remote":page}));
    let closed = app.settings(json!({"op":"snapshot","ticket":"after-close","remote":page}));
    assert_eq!(closed["event"], "error");

    // Removing the saved destination invalidates the grant even if the
    // exact same catalog is later restored.
    let remote = approve(app, "remove");
    fs::rename(CATALOG, "/client/removed").unwrap();
    let removed = app.settings(json!({"op":"snapshot","ticket":"missing","remote":remote}));
    assert_eq!(removed["code"], "scope", "{removed}");
    fs::rename("/client/removed", CATALOG).unwrap();
    let restored = app.settings(json!({"op":"snapshot","ticket":"back","remote":remote}));
    assert_eq!(restored["code"], "scope", "{restored}");
}

fn save(app: &mut App, remote: Option<&Value>, provider: &Provider) -> Value {
    let mut request = json!({"ticket":"save-local","op":"save","revision":0,
        "draft":{"alias":"Identical","kind":"custom","endpoint":provider.url}});
    if let Some(remote) = remote {
        request["remote"] = remote.clone();
        request["ticket"] = json!("save-remote");
    }
    let discovery = provider.discover();
    let response = app.settings(request);
    assert_eq!(response["event"], "result", "{response}");
    discovery.join().unwrap();
    let snapshot = &response["snapshot"];
    assert_eq!(snapshot["profile"], "simple");
    let account = &snapshot["providers"][0];
    assert_eq!(account["endpoint"], provider.url);
    assert_eq!(account["has_key"], false);
    account["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == MODEL)
        .unwrap()["choice"]
        .clone()
}
