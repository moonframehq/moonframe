use super::*;

// A second hard link keeps the bytes identical at the approval check,
// then fails the publication worker's single-link destination check.
fn fail_and_retry(ws: &mut Workspace, file: PathBuf, mut request: Value) {
    clear_pick();
    let before = fs::read_to_string(&file).unwrap();
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    run_on_worker(ws, &mut agent, &rx, move || {
        request["revision"] = bridge.handle_wire(&json!({"method":"status"}))["revision"].clone();
        let ack = bridge.handle_wire(&request);
        assert_eq!(ack["proposed"], true, "{ack}");
        let summary = bridge.handle_review_command(&json!({"review":"summary"}));
        let approve = json!({"review":"approve","token":summary["token"]});
        let link = file.with_extension("backup");
        fs::hard_link(&file, &link).unwrap();
        let failed = bridge.handle_review_command(&approve);
        assert_eq!(failed["ok"], false, "{failed}");
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        fs::remove_file(link).unwrap();
        let receipt = bridge.handle_wire(&json!({
            "method":"outcome","revision":ack["revision"],"proposal":ack["proposal"]
        }));
        assert_eq!(receipt["state"], "denied", "{receipt}");
        assert_eq!(receipt["written"], false);
        assert_eq!(
            bridge.handle_review_command(&json!({"review":"summary"}))["pending"],
            false
        );
        let retry = bridge.handle_wire(&request);
        assert_eq!(retry["proposed"], true, "{retry}");
        assert_ne!(ack["proposal"], retry["proposal"]);
        assert_eq!(bridge.handle_review_command(&approve)["error"], "stale");
        let fresh = bridge.handle_review_command(&json!({"review":"summary"}));
        let written =
            bridge.handle_review_command(&json!({"review":"approve","token":fresh["token"]}));
        assert_eq!(written["state"], "written", "{written}");
        assert_ne!(fs::read_to_string(&file).unwrap(), before);
    });
}

#[test]
fn failed_layout_publication_allows_fresh_approval() {
    let (dir, _) = stage_relay(260);
    let caps = std::collections::BTreeMap::from([("messaging".to_owned(), true)]);
    let mut ws = Workspace::open_with_capabilities(dir.path(), false, None, caps);
    seed_relay(&mut ws, 260);
    fail_and_retry(
        &mut ws,
        dir.path().join("components/conversation-list.luau"),
        json!({"method":"propose_site"}),
    );
}

#[test]
fn failed_threshold_publication_allows_fresh_approval() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("mods/browser")).unwrap();
    let file = root.join("mods/browser/main.luau");
    fs::write(
        &file,
        r#"local SIZE_MIN = 280
return mod {
    init = function() return { width = 240 } end,
    view = function(state)
        local decision = ui.width_decision {
            feature = "file_size", public = true, prop = state.width,
            constant = "SIZE_MIN", minimum = SIZE_MIN,
        }
        return ui.row {
            msg = "pick",
            semantic = { action = "file.open", id = "readme" },
            layout = decision,
            ui.text "README.md",
            decision.shown and ui.text "1.2 KB",
        }
    end,
}"#,
    )
    .unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod { view = function() return ui.mount "browser" end }"#,
    )
    .unwrap();
    let mut ws = Workspace::open(root, false);
    fail_and_retry(
        &mut ws,
        file,
        json!({
            "method":"propose_site","owner":"browser","action":"file.open","id":"readme","change":"c1"
        }),
    );
}
