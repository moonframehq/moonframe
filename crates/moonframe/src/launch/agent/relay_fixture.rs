// Relay staged for the agent's tests, and a worker beside its window.

const RELAY_FORBIDDEN: &[&str] = &[
    ".luau",
    "TIME_BELOW_MINIMUM",
    "conversation-list",
    "sidebar#",
    "select_chat",
    "\"owner\"",
    "\"id\"",
    "\"action\"",
    "\"source\"",
    "\"path\"",
    "Ana Souza",
    "Kenji Mori",
    "4819#",
    "Train tickets",
    "Unsent secret draft",
    "9:41",
];

fn assert_no_relay_leak(value: &Value) {
    let raw = value.to_string();
    for token in RELAY_FORBIDDEN {
        assert!(!raw.contains(token), "leaked {token:?} in {raw}");
    }
}

fn stage_relay(width: u32) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(root.join("mods/sidebar")).unwrap();
    fs::create_dir_all(root.join("mods/thread")).unwrap();
    fs::create_dir_all(root.join("components")).unwrap();
    fs::copy(
        repo.join("examples/relay/mods/sidebar/main.luau"),
        root.join("mods/sidebar/main.luau"),
    )
    .unwrap();
    fs::copy(
        repo.join("examples/relay/style.luau"),
        root.join("style.luau"),
    )
    .unwrap();
    fs::write(
        root.join("mods/thread/main.luau"),
        r#"return mod {
            init = function() return { draft = "Unsent secret draft" } end,
            update = function(state, msg)
                if type(msg) == "table" and msg.draft ~= nil then state.draft = msg.draft end
            end,
            view = function(state)
                return ui.column { ui.input { id = "relay-draft", value = state.draft } }
            end,
        }"#,
    )
    .unwrap();
    for name in [
        "avatar",
        "confirm",
        "conversation-list",
        "count-bubble",
        "dialog",
        "kbd",
        "pill-tabs",
        "search-field",
    ] {
        fs::copy(
            repo.join(format!("app/components/{name}.luau")),
            root.join(format!("components/{name}.luau")),
        )
        .unwrap();
    }
    fs::write(
        root.join("main.luau"),
        format!(
            "return mod {{ view = function() return ui.row {{ grow = true, gap = 'none', \
             ui.column {{ width = {width}, shrink = false, ui.mount 'sidebar' }}, \
             ui.column {{ grow = true, ui.mount 'thread' }} }} end }}"
        ),
    )
    .unwrap();
    let orig = fs::read_to_string(root.join("components/conversation-list.luau")).unwrap();
    (dir, orig)
}

fn seed_relay(ws: &mut Workspace, width: u32) {
    assert!(
        ws.problems().is_empty(),
        "workspace problems: {:?}",
        ws.problems()
    );
    ws.send(
        "sidebar",
        "sidebar",
        Data::map([("pane", true.into()), ("width", i64::from(width).into())]),
    );
    ws.set_host(
        "relay",
        Data::map([
            (
                "conversations",
                Data::List(vec![
                    Data::map([
                        ("id", "ana".into()),
                        ("name", "Ana Souza".into()),
                        (
                            "preview",
                            "Train tickets & gate code: 4819# — platform 4 at 9:10 AM.".into(),
                        ),
                        ("time", "9:41".into()),
                        ("online", true.into()),
                        ("verified", true.into()),
                    ]),
                    Data::map([
                        ("id", "kenji".into()),
                        ("name", "Kenji Mori".into()),
                        ("preview", "Photos from Saturday".into()),
                        ("time", "Tue".into()),
                        ("unread", 3_i64.into()),
                    ]),
                ]),
            ),
            ("selected", "ana".into()),
            ("filter", "all".into()),
            ("search", "".into()),
        ]),
    );
}

fn run_on_worker<T: Send + 'static>(
    ws: &mut Workspace,
    agent: &mut WindowAgent,
    wakes: &mpsc::Receiver<()>,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let _ = tx.send(work());
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while wakes.try_recv().is_ok() {
            let _ = agent.drain_live(ws);
        }
        if let Ok(result) = rx.try_recv() {
            let _ = handle.join();
            return result;
        }
        if handle.is_finished() {
            let _ = handle.join();
            // It may have sent the result since the look above.
            return rx
                .try_recv()
                .expect("worker panicked before sending result");
        }
        assert!(Instant::now() < deadline, "worker timed out");
        thread::sleep(Duration::from_millis(1));
    }
}
