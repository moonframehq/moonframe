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

fn property_request(sheet: &Value, property: &str, undo: bool) -> Value {
    json!({"review":"preview_property","revision":sheet["revision"],
        "generation":sheet["generation"],"property":property,"undo":undo})
}

fn editor_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/property-inspector")
}

fn render_editor(sheet: &Value, preview: &Value) -> String {
    let mut editor = Workspace::open(editor_root().as_path(), false);
    let data = moonframe_providers::from_json(&json!({"screen":1,"sheet":sheet,"preview":preview}))
        .unwrap();
    editor.set_host("reviewer", data);
    assert!(editor.problems().is_empty(), "{:?}", editor.problems());
    assert!(!editor.has_outgoing());
    format!(
        "{:?}",
        editor.slot(moonframe_core::SHELL).unwrap().view().unwrap()
    )
}

#[test]
fn visual_editor_reviews_two_properties_then_undoes_first_without_losing_input() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let demo = editor_root().join("demo");
    let file = root.join("mods/card/main.luau");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::copy(demo.join("main.luau"), root.join("main.luau")).unwrap();
    fs::copy(demo.join("mods/card/main.luau"), &file).unwrap();
    let original = fs::read_to_string(&file).unwrap();
    let mut ws = Workspace::open(root.as_path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    for (property, undo, expected) in [
        ("label_weight", false, "semibold"),
        ("padding", false, "large"),
        ("label_weight", true, "normal"),
        ("padding", true, "small"),
    ] {
        let rev = record(&ws);
        let b = bridge.clone();
        let before = fs::read_to_string(&file).unwrap();
        let path = file.clone();
        run_on_worker(&mut ws, &mut agent, &rx, move || {
            let sheet = b.handle_review_command(&json!({"review":"properties"}));
            private(&sheet);
            assert_eq!(sheet["revision"], rev, "{sheet}");
            assert_eq!(sheet["measured"]["bounds"][2], 180.0);
            assert!(
                sheet["choices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["property"] == property && c["undo"] == undo),
                "{sheet}"
            );
            let ui = render_editor(&sheet, &Value::Null);
            assert!(
                ui.contains("Measured hit")
                    && ui.contains("Label weight")
                    && ui.contains("Padding"),
                "{ui}"
            );
            let req = property_request(&sheet, property, undo);
            assert!(b.handle_wire(&req).get("error").is_some());
            let bad = property_request(&sheet, property, !undo);
            assert_eq!(b.handle_review_command(&bad)["ok"], false);
            let mut extra = req.clone();
            extra["path"] = json!("other");
            assert_eq!(b.handle_review_command(&extra)["ok"], false);
            let first = b.handle_review_command(&req);
            assert_eq!(first["sample"][property], expected, "{first}");
            private(&first);
            let ui = render_editor(&sheet, &first);
            assert!(
                ui.contains("Reject")
                    && ui.contains(if undo {
                        "Approve undo"
                    } else {
                        "Approve change"
                    }),
                "{ui}"
            );
            assert_eq!(
                b.handle_review_command(&json!({"review":"reject","token":first["token"]}))["ok"],
                true
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            let again = b.handle_review_command(&req);
            assert_ne!(first["token"], again["token"]);
            assert_eq!(
                b.handle_review_command(&json!({"review":"approve","token":first["token"]}))["ok"],
                false
            );
            let written =
                b.handle_review_command(&json!({"review":"approve","token":again["token"]}));
            assert_eq!(written["state"], "written", "{written}");
        });
        ws.reload();
        let b = bridge.clone();
        run_on_worker(&mut ws, &mut agent, &rx, move || {
            let sheet = b.handle_review_command(&json!({"review":"properties"}));
            assert_eq!(sheet["state"], "loaded", "{sheet}");
            assert_eq!(sheet["choices"], json!([]));
        });
        if property == "padding" && !undo {
            ws.send(
                "card",
                "card",
                Data::map([
                    ("edit", Data::Bool(true)),
                    ("value", Data::from("private-later")),
                ]),
            );
        }
        if undo {
            assert_eq!(
                ws.slot("card").unwrap().state_field("draft"),
                Some(Data::from("private-later"))
            );
            if property == "label_weight" {
                assert_eq!(
                    fs::read_to_string(&file).unwrap(),
                    original.replace("padding = \"small\"", "padding = \"large\"")
                );
            }
        }
    }
    assert_eq!(fs::read_to_string(file).unwrap(), original);
    clear_pick();
}

#[test]
fn visual_editor_read_only_and_same_revision_repick() {
    let (_dir, mut ws, file) = fixture();
    let (mut agent, bridge) = connect_in_process(None);
    let (tx, rx) = mpsc::channel();
    agent.install(
        &mut ws,
        Arc::new(move || {
            let _ = tx.send(());
        }),
    );
    let revision = record(&ws);
    let b = bridge.clone();
    let old = run_on_worker(&mut ws, &mut agent, &rx, move || {
        b.handle_review_command(&json!({"review":"properties"}))
    });
    assert_eq!(record(&ws), revision);
    let b = bridge.clone();
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        assert_eq!(
            b.handle_review_command(&property_request(&old, "label_weight", false))["ok"],
            false
        );
    });
    LAST_PICK.with(|slot| slot.borrow_mut().as_mut().unwrap().action = None);
    run_on_worker(&mut ws, &mut agent, &rx, move || {
        let sheet = bridge.handle_review_command(&json!({"review":"properties"}));
        assert_eq!(sheet["choices"], json!([]));
        assert!(sheet.get("owner").is_none());
        assert!(render_editor(&sheet, &Value::Null).contains("Read only"));
    });
    assert_eq!(fs::read_to_string(file).unwrap(), SOURCE);
    clear_pick();
}

#[test]
#[ignore = "on-demand property sheet timing, run with --ignored --nocapture"]
fn property_sheet_cost() {
    use crate::launch::agent::{
        discover::{SourceMap, discover},
        review::inspector::properties::measure_sheet,
    };
    let (_dir, ws, _file) = fixture();
    record(&ws);
    let mut state = HostState::new(None, true);
    let sources = SourceMap::new();
    let mut discovery = Vec::new();
    let mut sheets = Vec::new();
    for _ in 0..1000 {
        let now = Instant::now();
        std::hint::black_box(discover(&ws, &state, &sources));
        discovery.push(now.elapsed().as_nanos());
        let now = Instant::now();
        let sheet = std::hint::black_box(measure_sheet(&ws, &mut state));
        sheets.push(now.elapsed().as_nanos());
        assert_eq!(sheet["declared"]["label_weight"], "normal");
    }
    for (name, mut times) in [("discovery", discovery), ("sheet", sheets)] {
        times.sort_unstable();
        eprintln!("{name} p50={} ns p95={} ns", times[500], times[950]);
    }
    clear_pick();
}
