//! One clean Simple chat per process. The runner supplies an empty profile and
//! a natural-language prompt. No connected accounts or plugin approvals.
#[path = "../../../moonframe-core/tests/support/simple_manifest.rs"]
mod simple_manifest;

use {
    super::*,
    moonframe_core::{AppLayer, Roots, Workspace},
    moonframe_providers::{Editable, set_editable},
    std::{
        env, fs,
        time::{Duration, Instant},
    },
};

fn data(value: Value) -> Data {
    moonframe_providers::from_json(&value).unwrap()
}

#[test]
#[ignore = "requires a signed-in agent and spends its tokens"]
fn prompt_to_app() {
    let dir = PathBuf::from(env::var("SIMPLE_CASE").unwrap());
    let prompt = fs::read_to_string(dir.join("prompt.txt")).unwrap();
    let agent = env::var("SIMPLE_AGENT").unwrap_or_else(|_| "codex".to_owned());
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let user = dir.join("user");
    let mods = user.join("mods");
    fs::create_dir(&user).unwrap();
    fs::create_dir(&mods).unwrap();
    let app = root.join("apps/simple");
    let toolbox = root.join("app");
    let packages = simple_manifest::packages(&root, None).unwrap();
    let mut layers = vec![("toolbox".to_owned(), toolbox.clone())];
    layers.extend(packages.iter().cloned().map(|p| ("package".to_owned(), p)));
    layers.extend([
        ("app".to_owned(), app.clone()),
        ("user".to_owned(), user.clone()),
    ]);
    let paths = layers
        .iter()
        .map(|(role, path)| json!({"role":role,"path":path}))
        .collect::<Vec<_>>();
    set_editable(Editable {
        title: "Simple".into(),
        layers,
        app: app.clone(),
        writable: user.clone(),
        workdir: user.clone(),
        ..Default::default()
    });
    let roots = Roots::profile(
        toolbox,
        packages,
        Some(AppLayer {
            path: app,
            keep: vec![],
        }),
        None,
        user,
    );
    let mut ws = Workspace::open(roots, false);
    ws.set_host("acp", data(json!({"target":{"layers":paths}})));
    ws.set_host(
        "chat",
        data(json!({"available":true,"default":agent,"agents":[agent],"cwd":mods,"chats":[]})),
    );
    ws.take_outbox();
    let began = Instant::now();
    let talk = "shell/agent-chat#talk-1";
    ws.send(talk, talk, data(json!({"msg":"send","value":prompt})));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, _, start) = ws
        .take_outbox()
        .into_iter()
        .find(|(_, _, m)| m.get("start").is_some())
        .unwrap();
    let mut start = to_json(&start);
    let ms = began.elapsed().as_secs_f64() * 1000.;
    let context = start["context"].as_str().unwrap();
    fs::write(dir.join("brief.txt"), context).unwrap();
    fs::write(
        dir.join("route.json"),
        json!({"send_ms":ms,"agent":agent,"cwd":start["cwd"]}).to_string(),
    )
    .unwrap();
    if agent == "codex" {
        start["mode"] = json!("auto");
    }
    let settings = json!({"starters":["shell"], "cwd":"user:mods", "store":dir.join("chats.json"),
        "agent":agent,"versions":true,"repair_windows":true,"builds":true,"asks":true,"list_only":["window-*"]});
    let (host, seen) = host(&settings.to_string(), &dir);
    let mut chats = Chats::default();
    chats.start(&host).unwrap();
    chats.receive(&host, "shell", data(start));
    let ack = replies(&seen)
        .into_iter()
        .find(|v| v["chat"].is_string())
        .unwrap_or_else(|| panic!("start failed: {:?}", replies(&seen)));
    let id = ack["chat"].as_str().unwrap();
    let folder = PathBuf::from(ack["cwd"].as_str().unwrap());
    assert!(folder.starts_with(&mods));
    let path = folder.join("main.luau");
    chats.receive(
        &host,
        "shell",
        data(json!({"chat":id,"prompt":prompt,"id":"agent-chat","typed":true})),
    );
    assert!(lock(&chats.state).chat(id).unwrap().validation.is_some());
    let mut first = None;
    let mut working = false;
    let mut last = String::new();
    let timeout = env::var("SIMPLE_TIMEOUT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(240);
    loop {
        chats.tick(&host);
        let chat = &published(&seen)["chats"][0];
        let view = &chat["view"];
        let status = view["status"].as_str().unwrap_or("");
        let phase = chat["status"].as_str().unwrap_or("");
        if path.is_file() && first.is_none() {
            first = Some(began.elapsed().as_secs_f64());
        }
        let now = format!("{phase}/{status}");
        if now != last {
            eprintln!("{now}");
            last = now;
        }
        working |= status == "working";
        let (busy, repairs, checks) = {
            let state = lock(&chats.state);
            let current = state.chat(id).unwrap();
            let run = current.validation.as_ref().unwrap();
            let pending = run.sent > 0
                && run.sent == run.checks.len()
                && current.transcript.as_ref().is_some_and(|t| {
                    t.entries
                        .iter()
                        .filter(|e| matches!(e.kind, EntryKind::User { .. }))
                        .count()
                        <= run.sent
                });
            (
                state.versions.waits(current)
                    || pending
                    || current.transcript.as_ref().is_some_and(|t| {
                        t.turn.is_some() || t.status != herdr_chat_protocol::Status::Idle
                    }),
                run.sent,
                run.checks.clone(),
            )
        };
        let done = matches!(phase, "failed" | "ended")
            || matches!(status, "failed" | "exited")
            || view["waiting"] == true
            || chat["waiting"] == true
            || (!busy
                && status == "idle"
                && (working || view["rows"].as_array().is_some_and(|r| r.len() > 1)));
        if done || began.elapsed().as_secs() > timeout {
            let result = json!({
                "repairs": repairs, "checks": checks,
                "first_s": first, "elapsed_s": began.elapsed().as_secs_f64(),
                "timed_out": !done, "phase": phase, "status": status, "file": path.is_file(),
                "model": view["model"]["current"], "message": view["message"],
            });
            fs::write(dir.join("result.json"), result.to_string()).unwrap();
            chats.receive(&host, "shell", data(json!({"close":id})));
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
}
