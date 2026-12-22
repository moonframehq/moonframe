//! The real picker, workspace, Luau loader and bounded client.
// keep-sorted start
mod actions;
mod edits;
mod guard_input;
mod large;
mod picked;
mod prefix;
mod save;
mod site;
mod threshold;
// keep-sorted end

use {
    crate::window_agent::{AgentClient, State, WindowAgent},
    moonframe_core::{CaptureGrant, Data, Workspace},
    serde_json::{Value, json},
    std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    },
    tempfile::TempDir,
};

// The reviewed writer requires an exclusive rename. Other platforms still
// exercise proposal, preview, approval and the worker's refusal.
const REVIEWED_WRITES: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
));

fn assert_unwritten(result: &Value) {
    assert_eq!(result["state"], "denied");
    assert_eq!(result["written"], false);
    assert!(result.get("confirmation").is_none());
}

const GRANT: CaptureGrant<'static> = CaptureGrant {
    owner: "note#left",
    inputs: &["privateTopic"],
};
const NOTE: &str = r#"return mod {
    init=function(previous) return previous or {body="private state"} end,
    view=function(s,app,p)
        return ui.button {(p and p.label or "") .. s.body .. (app.privateTopic or ""), msg="private message"}
    end
}"#;

fn app() -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.luau"),
        r#"return mod {
        init=function(prior) return prior or {shown=true} end,
        update=function(s) s.shown=not s.shown end,
        view=function(s)
            if not s.shown then return ui.text "closed" end
            return ui.mount {"note",id="left",props={label="private title"}}
        end
    }"#,
    )
    .unwrap();
    fs::create_dir_all(root.join("mods/note")).unwrap();
    fs::write(root.join("mods/note/main.luau"), NOTE).unwrap();
    let mut ws = Workspace::open(root, false);
    ws.set_host("privateTopic", Data::from("private field"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn install(ws: &mut Workspace, grant: CaptureGrant<'_>) -> (WindowAgent, AgentClient) {
    let (mut agent, client) = WindowAgent::new(grant);
    agent.install(ws, Arc::new(|| {}));
    (agent, client)
}

fn request(ws: &Workspace, agent: &mut WindowAgent, client: &AgentClient, input: Value) -> Value {
    let before = ws.views_run();
    let answer = client.submit(input).unwrap();
    agent.drain(ws);
    let result = answer.try_recv().unwrap();
    assert_eq!(before, ws.views_run());
    for secret in ["private", GRANT.owner, "note/main.luau"] {
        assert!(!result.to_string().contains(secret), "{result}");
    }
    result
}

#[test]
fn pick_checks_real_updates_and_reload_without_following_another_window_or_remount() {
    let (dir, mut ws) = app();
    let (_other, mut other) = app();
    let (mut agent, client) = install(&mut ws, GRANT);
    agent.install(&mut other, Arc::new(|| panic!("rebound wake")));
    other.finish_capture_pick(|_| panic!("rebound picker"));
    let status = json!({"method":"status"});
    assert_eq!(
        request(&ws, &mut agent, &client, status.clone()),
        json!({"state":"waiting"})
    );
    ws.finish_capture_pick(|_| Some(GRANT.owner.into()));
    let saved = request(&ws, &mut agent, &client, status.clone());
    assert_eq!(saved["state"], "ready", "{saved}");
    assert_eq!(saved["current"], true);
    let token = ws.component_revision(GRANT.owner, GRANT).unwrap();
    assert_eq!(saved["revision"], token);
    let verify = json!({"method":"verify","revision":token});
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone()),
        json!({"revision":token,"matches":true,"current":true})
    );
    assert_eq!(
        request(&other, &mut agent, &client, verify.clone())["error"]["code"],
        "stale"
    );
    ws.set_host("privateTopic", Data::from("changed"));
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone())["matches"],
        false
    );
    ws.set_host("privateTopic", Data::from("private field"));
    let file = dir.path().join("mods/note/main.luau");
    fs::write(&file, NOTE.replace("private message", "invisible edit")).unwrap();
    ws.reload();
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone()),
        json!({"revision":token,"matches":false,"current":false})
    );
    fs::write(&file, NOTE).unwrap();
    ws.reload();
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone()),
        json!({"revision":token,"matches":true,"current":false})
    );
    ws.send("shell", "shell", Data::Nil);
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone())["error"]["code"],
        "missing"
    );
    ws.send("shell", "shell", Data::Nil);
    assert_eq!(
        request(&ws, &mut agent, &client, verify.clone())["error"]["code"],
        "stale"
    );
    fs::write(&file, NOTE.replace("privateTopic", "anotherTopic")).unwrap();
    ws.reload();
    assert_eq!(
        ws.component_revision(GRANT.owner, GRANT)
            .unwrap_err()
            .code(),
        "denied"
    );
    assert_eq!(
        request(&ws, &mut agent, &client, verify)["error"]["code"],
        "stale"
    );
    let release = json!({"method":"release","revision":token});
    assert_eq!(
        request(&ws, &mut agent, &client, release.clone()),
        json!({"released":true})
    );
    assert_eq!(
        request(&ws, &mut agent, &client, release)["error"]["code"],
        "no_capture"
    );
    assert_eq!(
        request(&ws, &mut agent, &client, status),
        json!({"state":"released"})
    );
}

#[test]
fn denied_cancelled_and_wrong_picks_are_terminal() {
    for (owner, inputs, expected) in [
        (Some(GRANT.owner), &[][..], "denied"),
        (Some("note#right"), GRANT.inputs, "denied"),
        (None, GRANT.inputs, "missing"),
    ] {
        let (_dir, mut ws) = app();
        let (mut agent, client) = install(&mut ws, CaptureGrant { inputs, ..GRANT });
        ws.finish_capture_pick(|_| owner.map(String::from));
        ws.finish_capture_pick(|_| panic!("second pick"));
        assert_eq!(
            request(&ws, &mut agent, &client, json!({"method":"status"})),
            json!({"state":"rejected","error":{"code":expected}})
        );
    }
}

#[test]
fn closed_agent_cannot_collect_even_before_the_next_ui_wake() {
    let (_dir, mut ws) = app();
    let (mut agent, client) = install(&mut ws, GRANT);
    drop(client);
    ws.finish_capture_pick(|_| panic!("picked after EOF"));
    agent.drain(&ws);
    assert!(matches!(*agent.state.borrow(), State::Released));
    let (agent, client) = install(&mut ws, GRANT);
    drop(agent);
    ws.finish_capture_pick(|_| panic!("picked after close"));
    assert_eq!(
        client.submit(json!({"method":"status"})).unwrap_err(),
        "disconnected"
    );
}

#[test]
fn requests_cannot_add_authority_or_release_another_revision() {
    let (_dir, mut ws) = app();
    let (mut agent, client) = install(&mut ws, GRANT);
    ws.finish_capture_pick(|_| Some(GRANT.owner.into()));
    for req in [
        json!({"method":"status","owner":"shell"}),
        json!({"method":"verify","input":"privateTopic"}),
        json!({"method":"invoke"}),
        json!({"method":"release"}),
        json!({"method":"capture"}),
        json!({"method":"source"}),
        json!({"method":"status","grant":"operate"}),
    ] {
        assert_eq!(
            request(&ws, &mut agent, &client, req)["error"]["code"],
            "invalid_request"
        );
    }
    for method in ["release", "verify"] {
        assert_eq!(
            request(
                &ws,
                &mut agent,
                &client,
                json!({"method":method,"revision":"wrong"})
            )["error"]["code"],
            "stale"
        );
    }
    assert_eq!(
        request(&ws, &mut agent, &client, json!({"method":"status"}))["state"],
        "ready"
    );
    let description = request(&ws, &mut agent, &client, json!({"method":"describe"}));
    assert_eq!(description["permission"], "read");
    drop(client);
    agent.drain(&ws);
    assert!(matches!(*agent.state.borrow(), State::Released));
}

#[test]
fn private_stream_drives_the_picked_window_and_releases_on_eof() {
    let (_dir, mut ws) = app();
    let (mut agent, client) = WindowAgent::new(GRANT);
    let (wake, events) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = wake.send(());
        }),
    );
    ws.finish_capture_pick(|_| Some(GRANT.owner.into()));
    let revision = ws.component_revision(GRANT.owner, GRANT).unwrap();
    let thread = std::thread::spawn(move || {
        let mut output = Vec::new();
        let commands = format!(
            "{}\n{}\n",
            json!({"method":"status"}),
            json!({"method":"verify","revision":revision})
        );
        client.serve(commands.as_bytes(), &mut output).unwrap();
        String::from_utf8(output).unwrap()
    });
    // Each request plus a final wake on EOF. No timed polling.
    for _ in 0..3 {
        events.recv_timeout(Duration::from_secs(5)).unwrap();
        agent.drain(&ws);
    }
    let output = thread.join().unwrap();
    assert!(!output.contains("private"));
    let lines: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0]["state"], "ready");
    assert_eq!(lines[1]["matches"], true);
    assert!(matches!(*agent.state.borrow(), State::Released));
}

fn inbox() -> (Workspace, CaptureGrant<'static>) {
    use {
        moonframe_core::{AppLayer, Roots},
        std::path::Path,
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::hosted(
        root.join("app"),
        AppLayer {
            path: root.join("crates/moonframe-app/examples/window_agent"),
            keep: Vec::new(),
        },
        [],
        None,
    );
    let mut ws =
        Workspace::open_for_window(roots, false, None, [("messaging".to_owned(), true)].into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.send("inbox", "inbox", Data::map([("select", Data::from("2"))]));
    assert_eq!(
        ws.slot("inbox")
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .get("selected"),
        Some(&Data::from("2"))
    );
    let grant = CaptureGrant {
        owner: "inbox",
        inputs: &[],
    };
    (ws, grant)
}

/// Run with --nocapture to collect UI-side costs for the ten-row example.
/// Submit and receive outside the clock. Check every sample against the
/// original draw so a rejected request cannot look like a speedup.
#[test]
fn inbox_session_cost() {
    use std::time::Instant;
    let (mut ws, grant) = inbox();
    let token = ws.component_revision("inbox", grant).unwrap();
    let views = ws.views_run();
    let mut samples = Vec::new();
    for _ in 0..68 {
        let (mut agent, client) = install(&mut ws, grant);
        let start = Instant::now();
        ws.finish_capture_pick(|_| Some("inbox".into()));
        let pick = start.elapsed().as_nanos();
        let mut timed = |msg| {
            let reply = client.submit(msg).unwrap();
            let start = Instant::now();
            agent.drain(&ws);
            let elapsed = start.elapsed().as_nanos();
            (elapsed, reply.try_recv().unwrap())
        };
        let (status, ready) = timed(json!({"method":"status"}));
        assert_eq!(ready["state"], "ready", "{ready}");
        assert_eq!(ready["revision"], token);
        assert_eq!(ready["current"], true);
        let (verify, checked) = timed(json!({"method":"verify","revision":token}));
        assert_eq!(
            checked,
            json!({"revision":token,"matches":true,"current":true})
        );
        let (release, closed) = timed(json!({"method":"release","revision":token}));
        assert_eq!(closed, json!({"released":true}));
        assert_eq!(ws.views_run(), views);
        samples.push((pick, status, verify, release));
    }
    for (i, (pick, status, verify, release)) in samples.into_iter().skip(4).enumerate() {
        println!("session,{i},{pick},{status},{verify},{release}");
    }
}
