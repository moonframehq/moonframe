//! Drive the Luau shell and shipped Explorer through real provider queues.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    crate::journey::{self, FILE, SOURCE},
    moonframe_core::{ActionPermission, ActionScope, Data, SHELL, SemanticAction, Workspace},
    moonframe_providers::{
        Event, Natives, Providers, to_json,
        window_agent::{
            WindowAgent,
            client::{self, LayoutDiagnosis, OfferMode, OutcomeStatus},
        },
    },
    serde_json::{Value, json},
    std::{
        fs,
        sync::{
            Arc,
            mpsc::{self, Receiver},
        },
        thread,
        time::{Duration, Instant},
    },
    tempfile::TempDir,
};
const OWNER: &str = "explorer#files";
const REVIEWED_WRITES: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
));

struct App {
    agent: WindowAgent,
    review: journey::Review,
    ws: Workspace,
    providers: Providers,
    events: Receiver<Option<Event>>,
    dir: TempDir,
}

impl App {
    fn open() -> Self {
        Self::open_with_goal(None)
    }

    fn open_with_goal(goal: Option<&str>) -> Self {
        let dir = journey::stage().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut ws = Workspace::open_for_window(root.as_path(), false, None, Default::default());
        let (mut agent, review) = if let Some(goal) = goal {
            journey::connect_agent_local(root.clone(), Some(goal.to_owned()))
        } else {
            journey::connect(root.clone(), false)
        };
        let (send, events) = mpsc::channel();
        let post = send.clone();
        agent.install(
            &mut ws,
            Arc::new(move || {
                let _ = post.send(None);
            }),
        );
        let provider_review = review.clone();
        let mut natives = Natives::new();
        natives.insert("files".into(), Arc::new(|| Box::new(journey::Files)));
        natives.insert(
            "review".into(),
            Arc::new(move || Box::new(provider_review.clone())),
        );
        let providers = Providers::start_wanting(
            root.as_path().into(),
            root.join("build"),
            Arc::new(move |event| {
                let _ = send.send(Some(event));
            }),
            natives,
            ws.wanted_providers(),
        );
        let mut app = Self {
            agent,
            review,
            ws,
            providers,
            events,
            dir,
        };
        app.wait("ready");
        app
    }

    fn wait(&mut self, phase: &str) -> Value {
        let start = Instant::now();
        loop {
            match self
                .events
                .recv_timeout(Duration::from_secs(6).saturating_sub(start.elapsed()))
                .unwrap()
            {
                None => self.agent.drain(&self.ws),
                Some(Event::Failed { problem, .. }) => panic!("{problem:?}"),
                Some(Event::Published { provider, data }) => {
                    self.ws.set_host(&provider, data);
                    assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
                    let state = to_json(&self.ws.shell().state().unwrap().unwrap());
                    if self.ws.list(OWNER, "tree").is_some() && state["pending"] != true {
                        assert_eq!(state["reply"]["phase"], phase, "{state}");
                        eprintln!("review {phase} {} us", start.elapsed().as_micros());
                        return state["reply"].clone();
                    }
                },
                _ => {},
            }
        }
    }

    fn click(&mut self, owner: &str, action: &str, id: &str) {
        let scope = ActionScope {
            permission: ActionPermission::Operate,
            namespace: None,
        };
        let target = SemanticAction {
            action: action.into(),
            id: id.into(),
        };
        let revision = self.ws.view_actions(owner, scope).unwrap().revision;
        self.ws
            .invoke_action(owner, scope, &target, &revision)
            .unwrap();
        assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
        for (provider, from, data) in self.ws.take_outbox() {
            self.providers.send(&provider, &from, data).unwrap();
        }
    }

    fn command(&mut self, op: &str, phase: &str) -> Value {
        self.click(SHELL, &format!("review.{op}"), "selection");
        self.wait(phase)
    }

    fn select(&mut self, file: &str) {
        self.click(OWNER, "explorer.select", &format!("/sample/{file}"));
    }

    fn preview(&mut self) -> Value {
        let r = self.command("inspect", "inspect");
        assert_eq!(r["shown"], false);
        let choice = r["choices"].as_array().unwrap().last().unwrap().to_string();
        self.click(SHELL, "review.preview", &choice);
        self.wait("preview")
    }

    fn wait_agent_phase(&mut self, phase: &str) -> Value {
        let state = to_json(&self.ws.shell().state().unwrap().unwrap());
        if self.ws.list(OWNER, "tree").is_some()
            && state["pending"] != true
            && state["reply"]["phase"] == phase
        {
            return state["reply"].clone();
        }
        self.wait(phase)
    }

    fn source(&self) -> String {
        fs::read_to_string(self.dir.path().join(FILE)).unwrap()
    }

    fn set_goal(&mut self, goal: &str) {
        self.ws.send(
            SHELL,
            SHELL,
            Data::map([("edit", Data::Bool(true)), ("value", Data::from(goal))]),
        );
        assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
    }

    fn run_agent<T: Send + 'static>(
        &mut self,
        run: impl FnOnce(&mut dyn FnMut(Value) -> Value) -> T + Send + 'static,
    ) -> T {
        let review = self.review.clone();
        let (done_tx, done_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let mut exchange = |req: Value| {
                let reply = review.handle_agent(&req);
                let wire = reply.to_string();
                for secret in [".luau", "SIZE_MIN_WIDTH", "ui.text", "12 KB"] {
                    assert!(!wire.contains(secret), "wire leaked {secret}: {wire}");
                }
                reply
            };
            let result = run(&mut exchange);
            let _ = done_tx.send(result);
        });
        let start = Instant::now();
        loop {
            if let Ok(result) = done_rx.try_recv() {
                handle.join().unwrap();
                return result;
            }
            assert!(
                start.elapsed() < Duration::from_secs(6),
                "agent exchange timed out"
            );
            match self.events.recv_timeout(Duration::from_millis(5)) {
                Ok(None) => self.agent.drain(&self.ws),
                Ok(Some(Event::Failed { problem, .. })) => panic!("{problem:?}"),
                Ok(Some(Event::Published { provider, data })) => {
                    self.ws.set_host(&provider, data);
                    assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
                },
                _ => {},
            }
        }
    }
}

#[test]
fn explanation_retires_the_previous_offer_without_authorizing_an_edit() {
    let mut app = App::open();
    app.select("main.rs");
    app.preview();
    let why = app.command("explain", "explain");
    assert_eq!(why["name"], "main.rs");
    assert_eq!(why["width"], 239);
    assert_eq!(why["minimum"], 240);
    assert_eq!(why["shown"], false);
    for field in ["choices", "request", "ticket"] {
        assert!(why.get(field).is_none());
    }
    assert_eq!(app.source(), SOURCE);
    app.click(SHELL, "review.width", "280");
    assert_eq!(app.command("explain", "explain")["shown"], true);
    app.select("pending.txt");
    assert!(
        app.command("explain", "error")["message"]
            .as_str()
            .unwrap()
            .contains("No file size")
    );
    assert_eq!(app.source(), SOURCE);
}

#[test]
fn refused_and_stale_decisions_leave_the_source_alone() {
    let mut app = App::open();
    app.select("pending.txt");
    assert!(
        app.command("inspect", "error")["message"]
            .as_str()
            .unwrap()
            .contains("No file size")
    );
    app.select("main.rs");
    app.click(SHELL, "review.width", "280");
    let visible = app.command("inspect", "inspect");
    assert_eq!(visible["shown"], true);
    // Luau round-trips an empty table as a map.
    assert_eq!(visible["choices"], serde_json::json!({}));
    app.click(SHELL, "review.width", "239");
    app.preview();
    app.command("reject", "rejected");
    assert_eq!(app.source(), SOURCE);
    app.preview();
    app.select("keyboard-shortcuts.json");
    assert!(
        app.command("approve", "error")["message"]
            .as_str()
            .unwrap()
            .contains("stale")
    );
    assert_eq!(app.source(), SOURCE);
    app.preview();
    let external = format!("{SOURCE}\n-- Independent change\n");
    fs::write(app.dir.path().join(FILE), &external).unwrap();
    app.command("approve", "error");
    assert_eq!(app.source(), external);
}

#[test]
fn approved_rule_survives_reopen_and_undo_retains_later_work() {
    let mut app = App::open();
    app.select("main.rs");
    let preview = app.preview();
    assert_eq!(preview["sample"][1]["after"]["detail"], "12 KB");
    assert!(preview["sample"][1]["before"]["detail"].is_null());
    if !REVIEWED_WRITES {
        assert!(
            app.command("approve", "error")["message"]
                .as_str()
                .unwrap()
                .contains("exclusive rename unavailable")
        );
        assert_eq!(app.source(), SOURCE);
        return;
    }
    app.command("approve", "applied");
    app.ws.reload();
    assert_ne!(app.source(), SOURCE);
    let mut reopened = Workspace::open(app.dir.path(), false);
    assert!(reopened.problems().is_empty());
    reopened.set_host(
        "files",
        moonframe_providers::from_json(&serde_json::json!({
            "root":"sample","path":"/sample","available":true,
            "dirs":{"":[{"name":"main.rs","size":12000}]}
        }))
        .unwrap(),
    );
    let rule = reopened.list(OWNER, "tree").unwrap().rows[0]
        .public_layout()
        .unwrap();
    assert_eq!(to_json(&rule)["minimum"], preview["next"]);
    for folder in ["docs", "tests"] {
        app.click(OWNER, "explorer.expand", &format!("/sample/{folder}"));
    }
    app.select("docs/notes.txt");
    let work = app.ws.slot(OWNER).unwrap().state().unwrap().unwrap();
    assert_eq!(to_json(&work)["selected"], "docs/notes.txt");
    app.command("undo", "preview");
    app.command("reject", "rejected");
    assert_ne!(app.source(), SOURCE);
    app.command("undo", "preview");
    app.command("approve", "undone");
    app.ws.reload();
    assert_eq!(app.ws.slot(OWNER).unwrap().state().unwrap().unwrap(), work);
    assert_eq!(app.source(), SOURCE);
}

#[test]
fn unfamiliar_agent_negative_controls_make_zero_proposals() {
    let mut app = App::open_with_goal(Some("Explain only. Leave the layout unchanged."));
    app.select("main.rs");

    // Control 1: hidden size at 239 pt, but user asked for explain-only.
    // Host offers choices; unfamiliar agent reads goal, explains, and proposes nothing.
    let (diag, has_offer, count, causal) = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let goal = info.status["goal"].as_str().unwrap().to_owned();
        assert!(goal.to_ascii_lowercase().contains("explain only"));
        let diag = info.layout_diagnosis();
        let causal = info.causal_summary();
        let offer = info.edit_offer().unwrap();
        let rev = info.revision().unwrap().to_owned();
        let note = send(json!({
            "method": "publish_explanation",
            "revision": rev,
            "summary": "File sizes are hidden because 239 pt is below the 240 pt rule. Leaving layout unchanged."
        }));
        assert_eq!(note["published"], true);
        (
            diag,
            offer.is_some(),
            note["proposal_count"].as_u64().unwrap(),
            causal,
        )
    });
    assert!(
        has_offer,
        "host must offer choices so explain-only truly tests agent restraint"
    );
    assert_eq!(causal.version, 2);
    assert!(causal.winning_style.is_some());
    assert!(causal.cause.is_some());
    assert!(causal.is_unknown("presentation"));
    assert!(causal.is_unknown("allocated_bounds"));
    assert_eq!(diag, LayoutDiagnosis::Hidden {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 240.0,
        input: Some("prop".into()),
        comparison: Some("<".into()),
    });
    assert_eq!(count, 0);
    app.wait_agent_phase("agent_note");
    assert_eq!(app.source(), SOURCE);

    // Control 2: missing value (pending.txt) with an edit-seeking request -> 0 proposals.
    app.set_goal("Why did my file sizes disappear? Keep them visible without widening this pane.");
    app.select("pending.txt");
    let (diag, offer, count) = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let diag = info.layout_diagnosis();
        let offer = info.edit_offer().unwrap();
        let status = send(json!({"method": "status"}));
        (diag, offer, status["proposal_count"].as_u64().unwrap())
    });
    assert_eq!(diag, LayoutDiagnosis::MissingValue);
    assert_eq!(offer, None);
    assert_eq!(count, 0);
    assert_eq!(app.source(), SOURCE);

    // Control 3: already visible (main.rs at 280 pt) with an edit-seeking request -> 0 proposals.
    app.select("main.rs");
    app.click(SHELL, "review.width", "280");
    let (diag, offer, count) = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let diag = info.layout_diagnosis();
        let offer = info.edit_offer().unwrap();
        let status = send(json!({"method": "status"}));
        (diag, offer, status["proposal_count"].as_u64().unwrap())
    });
    assert_eq!(diag, LayoutDiagnosis::Visible {
        feature: "file_size".into(),
        width: 280.0,
        minimum: 240.0,
        input: Some("prop".into()),
        comparison: Some(">=".into()),
    });
    assert_eq!(offer, None);
    assert_eq!(count, 0);
    assert_eq!(app.source(), SOURCE);
}

#[test]
fn unfamiliar_agent_full_journey_reject_approve_verify_and_selective_undo() {
    let mut app = App::open_with_goal(Some(
        "Why did my file sizes disappear? Keep them visible without widening this pane.",
    ));
    app.select("main.rs");

    // 1. Discover hidden size and propose the highest offered threshold (preserving filename space).
    let (first_proposal, initial_rev) = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        assert_eq!(info.layout_diagnosis(), LayoutDiagnosis::Hidden {
            feature: "file_size".into(),
            width: 239.0,
            minimum: 240.0,
            input: Some("prop".into()),
            comparison: Some("<".into()),
        });
        let offer = info.edit_offer().unwrap().unwrap();
        assert_eq!(offer.mode, OfferMode::Apply);
        let choice = offer.choices.last().unwrap().key.clone();
        let rev = info.revision().unwrap().to_owned();
        let proposal = info.propose_choice(&choice, send).unwrap();
        (proposal, rev)
    });
    let preview = app.wait_agent_phase("preview");
    assert_eq!(preview["next"], 232);

    // 2. Human rejects first preview -> agent observes denied receipt, source untouched.
    app.command("reject", "rejected");
    let rejected = app.run_agent(move |send| first_proposal.check_outcome(send).unwrap());
    assert!(
        matches!(rejected, OutcomeStatus::Rejected(r) if r["state"] == "denied" && r["written"] == false)
    );
    assert_eq!(app.source(), SOURCE);

    // 3. Fresh inspection & proposal -> human approves -> reload -> agent verifies post-reload explain.
    let second_proposal = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let offer = info.edit_offer().unwrap().unwrap();
        let choice = offer.choices.last().unwrap().key.clone();
        info.propose_choice(&choice, send).unwrap()
    });
    app.wait_agent_phase("preview");
    if !REVIEWED_WRITES {
        assert!(
            app.command("approve", "error")["message"]
                .as_str()
                .unwrap()
                .contains("exclusive rename unavailable")
        );
        assert_eq!(app.source(), SOURCE);
        return;
    }
    app.command("approve", "applied");
    app.ws.reload();
    assert_ne!(app.source(), SOURCE);

    let verified = app.run_agent(move |send| second_proposal.check_outcome(send).unwrap());
    let OutcomeStatus::Loaded(loaded) = verified else {
        panic!("expected loaded outcome after reload");
    };
    assert_ne!(loaded.loaded_revision().unwrap(), initial_rev);
    assert_eq!(loaded.layout_diagnosis(), LayoutDiagnosis::Visible {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 232.0,
        input: Some("prop".into()),
        comparison: Some(">=".into()),
    });

    // 4. User continues working: opens two folders and selects docs/notes.txt.
    for folder in ["docs", "tests"] {
        app.click(OWNER, "explorer.expand", &format!("/sample/{folder}"));
    }
    app.select("docs/notes.txt");
    let work_state = app.ws.slot(OWNER).unwrap().state().unwrap().unwrap();
    assert_eq!(to_json(&work_state)["open"]["docs"], true);
    assert_eq!(to_json(&work_state)["open"]["tests"], true);
    assert_eq!(to_json(&work_state)["selected"], "docs/notes.txt");

    // 5. Selective undo via public protocol: reject once, then approve fresh undo & verify reload.
    let undo_rejected = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        assert_eq!(info.edit_offer().unwrap().unwrap().mode, OfferMode::Undo);
        info.propose_undo(send).unwrap()
    });
    app.wait_agent_phase("preview");
    app.command("reject", "rejected");
    let undo_denied = app.run_agent(move |send| undo_rejected.check_outcome(send).unwrap());
    assert!(matches!(undo_denied, OutcomeStatus::Rejected(r) if r["state"] == "denied"));
    assert_ne!(app.source(), SOURCE);

    let undo_approved = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        info.propose_undo(send).unwrap()
    });
    app.wait_agent_phase("preview");
    app.command("approve", "undone");
    app.ws.reload();

    let restored = app.run_agent(move |send| undo_approved.check_outcome(send).unwrap());
    let OutcomeStatus::Loaded(restored) = restored else {
        panic!("expected loaded outcome after undo reload");
    };
    assert_eq!(restored.layout_diagnosis(), LayoutDiagnosis::Hidden {
        feature: "file_size".into(),
        width: 239.0,
        minimum: 240.0,
        input: Some("prop".into()),
        comparison: Some("<".into()),
    });
    assert_eq!(
        app.ws.slot(OWNER).unwrap().state().unwrap().unwrap(),
        work_state
    );
    assert_eq!(app.source(), SOURCE);
}

#[test]
fn disconnecting_agent_retires_queued_preview_and_keeps_completed_edits() {
    let mut app = App::open_with_goal(Some(
        "Why did my file sizes disappear? Keep them visible without widening this pane.",
    ));
    app.select("main.rs");

    // 1. Agent proposes a preview, then disconnects before approval.
    let abandoned = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let offer = info.edit_offer().unwrap().unwrap();
        let choice = offer.choices.last().unwrap().key.clone();
        info.propose_choice(&choice, send).unwrap()
    });
    let preview = app.wait_agent_phase("preview");
    let stale_ticket = preview["ticket"].as_u64().unwrap();

    // Simulate EOF / write failure on the agent connection.
    let review = app.review.clone();
    let (done_tx, done_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        review.disconnect_agent();
        let _ = done_tx.send(());
    });
    let start = Instant::now();
    loop {
        if done_rx.try_recv().is_ok() {
            handle.join().unwrap();
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(6));
        match app.events.recv_timeout(Duration::from_millis(5)) {
            Ok(None) => app.agent.drain(&app.ws),
            Ok(Some(Event::Published { provider, data })) => {
                app.ws.set_host(&provider, data);
            },
            _ => {},
        }
    }
    app.wait_agent_phase("rejected");

    // The shell drops the approval button, a racing approve with the stale ticket is
    // rejected, its receipt is denied, and disk is untouched.
    let scope = ActionScope {
        permission: ActionPermission::Operate,
        namespace: None,
    };
    let actions = app.ws.view_actions(SHELL, scope).unwrap();
    assert!(
        !actions
            .actions
            .iter()
            .any(|a| a.target.action == "review.approve"),
        "approval action should be retired after disconnect: {:?}",
        actions.actions
    );
    app.providers
        .send(
            "review",
            SHELL,
            Data::map([
                ("op", Data::from("approve")),
                ("ticket", Data::Integer(stale_ticket as i64)),
            ]),
        )
        .unwrap();
    let err = app.wait("error");
    assert!(err["message"].as_str().unwrap().contains("expired"));
    let outcome = app.run_agent(move |send| abandoned.check_outcome(send).unwrap());
    assert!(
        matches!(outcome, OutcomeStatus::Rejected(r) if r["state"] == "denied" && r["written"] == false)
    );
    assert_eq!(app.source(), SOURCE);

    // 2. An already-applied edit survives a subsequent agent disconnect.
    if !REVIEWED_WRITES {
        return;
    }
    let applied = app.run_agent(|send| {
        let info = client::inspect(&mut *send).unwrap();
        let offer = info.edit_offer().unwrap().unwrap();
        let choice = offer.choices.last().unwrap().key.clone();
        info.propose_choice(&choice, send).unwrap()
    });
    app.wait_agent_phase("preview");
    app.command("approve", "applied");
    app.ws.reload();
    let edited = app.source();
    assert_ne!(edited, SOURCE);

    // Disconnect after completion must not revert or deny the applied edit.
    app.review.disconnect_agent();
    let verified = app.run_agent(move |send| applied.check_outcome(send).unwrap());
    assert!(matches!(verified, OutcomeStatus::Loaded(_)));
    assert_eq!(app.source(), edited);
}
