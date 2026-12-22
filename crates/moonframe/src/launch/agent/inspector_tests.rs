use {
    super::*,
    moonframe_core::{Node, Weight},
    moonframe_providers::window_agent::review::LabelSource,
};

const SOURCE: &str = r#"return mod {
    init = function(previous)
        return previous or { draft = "private-initial" }
    end,
    update = function(state, msg)
        if type(msg) == "table" and msg.draft then
            state.draft = msg.draft
            return state
        end
    end,
    view = function(state)
        return ui.column {
            ui.row {
                semantic = { action = "card.open", id = "heading" },
                msg = "open",
                ui.text { weight = "normal", "Heading" },
            },
            ui.text { state.draft },
        }
    end,
}"#;

fn record(ws: &Workspace) -> String {
    clear_pick();
    let Node::Stack(stack) = ws.slot("card").unwrap().view().unwrap() else {
        panic!("expected column");
    };
    let action = ws.inspector_action("card", &stack.children[0]).unwrap();
    let revision = action.0.clone();
    let rect = [0.0, 0.0, 180.0, 30.0];
    LAST_PICK.with(|slot| {
        *slot.borrow_mut() = Some(RecordedPick {
            owner: "card".into(),
            action: Some(action),
            layout: Some(LayoutObservation::from_rects("gpui", rect, rect)),
        });
    });
    revision
}

fn proposal(revision: &str, undo: bool) -> Value {
    let mut req = json!({
        "method":if undo { "propose_site_undo" } else { "propose_site" },
        "owner":"card","action":"card.open","id":"heading","revision":revision
    });
    if !undo {
        req["change"] = json!("semibold");
    }
    req
}

fn outcome(ack: &Value) -> Value {
    json!({"method":"outcome","proposal":ack["proposal"],"revision":ack["revision"]})
}

fn private(value: &Value) {
    let text = value.to_string();
    for forbidden in [
        "private-initial",
        "private-later",
        "private-before-reload",
        "main.luau",
        "state.draft",
        "ui.text",
        "mods/card",
        "grant_label_weight",
    ] {
        assert!(!text.contains(forbidden), "{text}");
    }
}

fn fixture() -> (tempfile::TempDir, Workspace, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("mods/card/main.luau");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, SOURCE).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod { view = function() return ui.mount "card" end }"#,
    )
    .unwrap();
    let ws = Workspace::open(root.as_path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws, file)
}

#[test]
fn inspector_weight_review_and_fresh_selective_undo() {
    let (_dir, mut ws, file) = fixture();
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    LAST_PICK.with(|slot| *slot.borrow_mut() = None);
    let b = bridge.clone();
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        let status = b.handle_wire(&json!({"method":"status"}));
        let grant = json!({"review":"grant_label_weight","revision":status["revision"]});
        assert_eq!(b.handle_review_command(&grant)["ok"], false);
        assert!(
            b.handle_wire(&json!({"method":"describe"}))
                .get("edit_site")
                .is_none()
        );
    });
    let rev = record(&ws);
    let b = bridge.clone();
    let (ack, token) = run_on_worker(&mut ws, &mut agent, &rx, move || {
        let req = proposal(&rev, false);
        assert_eq!(b.handle_wire(&req)["error"]["code"], "denied");
        let grant = json!({"review":"grant_label_weight","revision":rev});
        assert_eq!(b.handle_wire(&grant)["error"]["code"], "invalid_request");
        assert_eq!(b.handle_review_command(&grant)["ok"], true);
        let desc = b.handle_wire(&json!({"method":"describe"}));
        assert_eq!(desc["edit_site"]["field"], "weight");
        assert_eq!(desc["edit_site"]["choices"], json!(["semibold"]));
        private(&desc);
        for key in ["source", "path", "replacement", "approve", "token"] {
            let mut bad = req.clone();
            bad[key] = json!("return anything()");
            assert!(b.handle_wire(&bad).get("error").is_some());
        }
        let mut bad = req.clone();
        bad["id"] = json!("elsewhere");
        assert_eq!(b.handle_wire(&bad)["error"]["code"], "denied");
        let mut bad = req.clone();
        bad["change"] = json!("bold");
        assert!(b.handle_wire(&bad).get("error").is_some());
        let first = b.handle_wire(&req);
        assert_eq!(first["proposed"], true, "{first}");
        assert!(first.get("token").is_none());
        let summary = b.handle_review_command(&json!({"review":"summary"}));
        assert_eq!(summary["pending"], true);
        private(&summary);
        assert_eq!(
            summary["summary"]["items"][0]["detail"],
            "Normal → Semibold"
        );
        let token = summary["token"].as_u64().unwrap();
        assert_eq!(
            b.handle_review_command(&json!({"review":"approve"}))["ok"],
            false
        );
        assert_eq!(
            b.handle_wire(&json!({"method":"approve"}))["error"]["code"],
            "invalid_request"
        );
        assert_eq!(
            b.handle_review_command(&json!({"review":"reject","token":token}))["ok"],
            true
        );
        assert_eq!(b.handle_wire(&outcome(&first))["state"], "denied");
        assert_eq!(
            b.handle_review_command(&json!({"review":"summary"}))["pending"],
            false
        );
        let second = b.handle_wire(&req);
        let t2 = b.handle_review_command(&json!({"review":"summary"}))["token"]
            .as_u64()
            .unwrap();
        assert_ne!(token, t2);
        assert_eq!(
            b.handle_review_command(&json!({"review":"approve","token":token}))["error"],
            "stale"
        );
        assert_eq!(
            b.handle_review_command(&json!({"review":"reject","token":token}))["error"],
            "stale"
        );
        (second, t2)
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
    fs::write(&file, format!("{SOURCE}\n-- external edit")).unwrap();
    let b = bridge.clone();
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(
            b.handle_review_command(&json!({"review":"approve","token":token}))["error"],
            "conflict"
        );
        assert_eq!(b.handle_wire(&outcome(&ack))["state"], "conflict");
    });
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("{SOURCE}\n-- external edit")
    );
    fs::write(&file, SOURCE).unwrap();
    let rev = record(&ws);
    let b = bridge.clone();
    let stale_token = run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(
            b.handle_review_command(&json!({"review":"grant_label_weight","revision":rev}))["ok"],
            true
        );
        assert_eq!(b.handle_wire(&proposal(&rev, false))["proposed"], true);
        b.handle_review_command(&json!({"review":"summary"}))["token"]
            .as_u64()
            .unwrap()
    });
    ws.send(
        "card",
        "card",
        Data::map([("draft", Data::from("changed"))]),
    );
    let b = bridge.clone();
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(
            b.handle_review_command(&json!({"review":"approve","token":stale_token}))["error"],
            "stale"
        );
        assert!(
            b.handle_wire(&json!({"method":"describe"}))
                .get("edit_site")
                .is_none()
        );
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
    let rev = record(&ws);
    let b = bridge.clone();
    let applied = run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(
            b.handle_review_command(&json!({"review":"grant_label_weight","revision":rev}))["ok"],
            true
        );
        let req = proposal(&rev, false);
        let ack = b.handle_wire(&req);
        assert_eq!(ack["proposed"], true, "{ack}");
        let token = b.handle_review_command(&json!({"review":"summary"}))["token"]
            .as_u64()
            .unwrap();
        let written = b.handle_review_command(&json!({"review":"approve","token":token}));
        assert_eq!(written["state"], "written", "{written}");
        assert_eq!(b.handle_wire(&outcome(&ack))["state"], "written");
        assert_eq!(b.handle_wire(&req)["error"]["code"], "stale");
        ack
    });
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        SOURCE.replace("normal", "semibold")
    );
    ws.send(
        "card",
        "card",
        Data::map([("draft", Data::from("private-before-reload"))]),
    );
    let b = bridge.clone();
    let receipt = outcome(&applied);
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(b.handle_wire(&receipt)["state"], "written");
    });
    ws.reload();
    let target = SemanticAction {
        action: "card.open".into(),
        id: "heading".into(),
    };
    assert_eq!(
        LabelSource::weight(ws.slot("card").unwrap().view().unwrap(), &target),
        Some(Weight::Semibold)
    );
    let b = bridge.clone();
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        let loaded = b.handle_wire(&outcome(&applied));
        assert_eq!(loaded["state"], "loaded", "{loaded}");
        assert_eq!(loaded["confirmation"]["change"], "semibold");
        assert_eq!(loaded["draw"], "unobserved");
        private(&loaded);
        assert!(
            b.handle_wire(&json!({"method":"describe"}))
                .get("edit_site")
                .is_none()
        );
    });
    ws.send(
        "card",
        "card",
        Data::map([("draft", Data::from("private-later"))]),
    );
    let rev = record(&ws);
    let b = bridge.clone();
    let undone = run_on_worker(&mut ws, &mut agent, &rx, move || {
        let desc = b.handle_wire(&json!({"method":"describe"}));
        assert_eq!(desc["edit_site"]["mode"], "undo", "{desc}");
        private(&desc);
        let req = proposal(&rev, true);
        let first = b.handle_wire(&req);
        assert_eq!(first["proposed"], true, "{first}");
        let summary = b.handle_review_command(&json!({"review":"summary"}));
        assert_eq!(summary["summary"]["undo"], true);
        private(&summary);
        assert_eq!(
            b.handle_review_command(&json!({"review":"reject","token":summary["token"]}))["ok"],
            true
        );
        assert_eq!(b.handle_wire(&outcome(&first))["state"], "denied");
        let retry = b.handle_wire(&req);
        assert_eq!(retry["proposed"], true, "{retry}");
        let next = b.handle_review_command(&json!({"review":"summary"}));
        assert_ne!(next["token"], summary["token"]);
        assert_eq!(
            b.handle_review_command(&json!({"review":"approve","token":next["token"]}))["state"],
            "written"
        );
        retry
    });
    ws.reload();
    assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
    assert_eq!(
        ws.slot("card").unwrap().state_field("draft"),
        Some(Data::from("private-later"))
    );
    assert_eq!(
        LabelSource::weight(ws.slot("card").unwrap().view().unwrap(), &target),
        Some(Weight::Normal)
    );
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        let receipt = bridge.handle_wire(&outcome(&undone));
        assert_eq!(receipt["state"], "loaded", "{receipt}");
        assert_eq!(receipt["confirmation"]["change"], "normal");
        private(&receipt);
    });
    LAST_PICK.with(|slot| *slot.borrow_mut() = None);
}

#[test]
fn inspector_rejects_a_property_edit_that_changes_a_sibling() {
    let (_dir, mut ws, file) = fixture();
    let shared = SOURCE.replace(
        "return mod {",
        "local function label() return ui.text { weight = \"normal\", \"Heading\" } end\nreturn mod {",
    ).replace(
        "                ui.text { weight = \"normal\", \"Heading\" },",
        "                label(),",
    ).replace("ui.text { state.draft },", "label(),");
    fs::write(&file, &shared).unwrap();
    ws.reload();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let rev = record(&ws);
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        let grant =
            bridge.handle_review_command(&json!({"review":"grant_label_weight","revision":rev}));
        assert_eq!(grant["ok"], true, "{grant}");
        let denied = bridge.handle_wire(&proposal(&rev, false));
        assert_eq!(denied["error"]["code"], "unsupported", "{denied}");
        assert_eq!(
            bridge.handle_review_command(&json!({"review":"summary"}))["pending"],
            false
        );
    });
    assert_eq!(fs::read_to_string(file).unwrap(), shared);
    LAST_PICK.with(|slot| *slot.borrow_mut() = None);
}

fn preview(b: &SharedBridge, rev: &str) -> (Value, Value) {
    let grant = b.handle_review_command(&json!({"review":"grant_label_weight","revision":rev}));
    assert_eq!(grant["ok"], true, "{grant}");
    let ack = b.handle_wire(&proposal(rev, false));
    assert_eq!(ack["proposed"], true, "{ack}");
    let summary = b.handle_review_command(&json!({"review":"summary"}));
    (ack, json!({"review":"approve","token":summary["token"]}))
}

#[test]
fn cleared_pick_revokes_preview_even_after_same_revision_repick() {
    let (_dir, mut ws, file) = fixture();
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    for repick in [false, true] {
        let rev = record(&ws);
        let b = bridge.clone();
        let (ack, approve) = run_on_worker(&mut ws, &mut agent, &rx, move || preview(&b, &rev));
        clear_pick();
        assert!(current_pick().is_none());
        if repick {
            assert_eq!(record(&ws), ack["revision"]);
        }
        let b = bridge.clone();
        run_on_worker(&mut ws, &mut agent, &rx, move || {
            assert!(
                b.handle_wire(&json!({"method":"describe"}))
                    .get("edit_site")
                    .is_none()
            );
            assert_eq!(b.handle_review_command(&approve)["error"], "stale");
            assert_eq!(b.handle_wire(&outcome(&ack))["state"], "denied");
            if !repick {
                let grant = json!({"review":"grant_label_weight","revision":ack["revision"]});
                assert_eq!(b.handle_review_command(&grant)["ok"], false);
            }
        });
        assert_eq!(fs::read_to_string(&file).unwrap(), SOURCE);
    }
    clear_pick();
}

#[test]
fn failed_or_missing_module_after_write_releases_review() {
    for remove in [false, true] {
        let (_dir, mut ws, file) = fixture();
        let (mut agent, bridge) = connect_in_process(None);
        let (tx, rx) = mpsc::channel();
        agent.install(
            &mut ws,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );
        let rev = record(&ws);
        let b = bridge.clone();
        let ack = run_on_worker(&mut ws, &mut agent, &rx, move || {
            let (ack, approve) = preview(&b, &rev);
            assert_eq!(b.handle_review_command(&approve)["state"], "written");
            ack
        });
        if remove {
            fs::remove_file(&file).unwrap();
        } else {
            fs::write(&file, "return mod {").unwrap();
        }
        ws.reload();
        let b = bridge.clone();
        run_on_worker(&mut ws, &mut agent, &rx, move || {
            let receipt = b.handle_wire(&outcome(&ack));
            assert_eq!(receipt["state"], "load_failed", "{receipt}");
            assert_eq!(receipt["written"], true);
            assert!(receipt.get("confirmation").is_none());
            assert_eq!(b.handle_wire(&outcome(&ack)), receipt);
            assert!(b.call_ws(|_, state| Ok(state.weight.is_none())).unwrap());
        });
        fs::write(&file, SOURCE).unwrap();
        ws.reload();
        let rev = record(&ws);
        run_on_worker(&mut ws, &mut agent, &rx, move || {
            preview(&bridge, &rev);
        });
        clear_pick();
    }
}
