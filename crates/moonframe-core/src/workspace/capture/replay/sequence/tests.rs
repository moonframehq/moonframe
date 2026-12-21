use {
    super::{
        InteractionPreview, InteractionReplay, MAX_EFFECTS, MAX_PAYLOAD_BYTES, MAX_STEPS, Outcome,
    },
    crate::{
        ActionPermission, ActionScope, CaptureError, CaptureGrant, ComponentCapture, Data, SHELL,
        SemanticAction, Workspace,
    },
    std::{fs, thread},
};

const FLOW: &str = include_str!("flow.luau");
const GRANT: CaptureGrant<'static> = CaptureGrant {
    owner: SHELL,
    inputs: &[],
};
const OPERATE: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Operate,
};

fn target(id: &str) -> SemanticAction {
    SemanticAction {
        action: "private.step".into(),
        id: id.into(),
    }
}

fn project(source: &str) -> (Workspace, ComponentCapture) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let rev = ws.component_revision(SHELL, GRANT).unwrap();
    let capture = ws.capture_component(SHELL, &rev, GRANT).unwrap();
    dir.close().unwrap();
    (ws, capture)
}

fn prepare(
    ws: &Workspace,
    capture: &ComponentCapture,
    ids: &[&str],
) -> Result<InteractionReplay, CaptureError> {
    let targets: Vec<_> = ids.iter().map(|id| target(id)).collect();
    capture.prepare_interaction_replay(ws, GRANT, OPERATE, capture.revision(), &targets)
}

fn run(ws: &Workspace, capture: &ComponentCapture, ids: &[&str]) -> InteractionPreview {
    let job = prepare(ws, capture, ids).unwrap();
    thread::spawn(move || job.run()).join().unwrap().unwrap()
}

fn changed(effects: &[&'static str]) -> Result<Outcome, CaptureError> {
    Ok(Outcome {
        state_changed: true,
        view_changed: true,
        effects: effects.to_vec(),
    })
}

#[test]
fn real_clicks_redraw_in_order_and_every_send_stays_inert() {
    let (mut ws, cap) = project(FLOW);
    let revision = cap.revision().to_owned();
    let draws = ws.views_run();
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let first = run(&ws, &cap, &["advance", "advance", "publish", "finish"]);
    assert!(first.complete());
    assert_eq!(first.steps, [
        changed(&[]),
        changed(&[]),
        changed(&["provider", "app", "topic", "message", "message"]),
        changed(&[]),
    ]);
    first.check_current(&cap, &ws, GRANT, OPERATE).unwrap();
    let summary = first.summary();
    assert_eq!(summary.get("complete"), Some(&Data::Bool(true)));
    let public = format!("{summary:?}");
    for private in [
        "private",
        "advance",
        "publish",
        "finish",
        "main.luau",
        "provider:",
        "app:",
        "topic:",
        "shell",
        "secret",
        revision.as_str(),
    ] {
        assert!(!public.contains(private), "{public}");
    }
    assert_eq!(ws.views_run(), draws);
    assert_eq!(ws.component_revision(SHELL, GRANT).unwrap(), revision);
    assert_eq!(ws.slot(SHELL).unwrap().state().unwrap().unwrap(), state);
    assert!(ws.take_outbox().is_empty());
    assert!(ws.take_requests().is_empty());
    assert!(ws.topic("private-topic").is_none());
    assert!(cap.replay().unwrap().matches);
    let repeat = run(&ws, &cap, &["advance", "advance", "publish", "finish"]);
    assert_eq!(repeat.summary(), summary);
}

#[test]
fn a_failed_update_discards_mutation_stops_and_redacts_diagnostics() {
    let (ws, cap) = project(FLOW);
    let preview = run(&ws, &cap, &["advance", "fail", "advance", "publish"]);
    assert!(!preview.complete());
    assert_eq!(preview.steps, [changed(&[]), Err(CaptureError::Replay)]);
    assert_eq!(
        preview.summary(),
        Data::map([
            ("version", Data::Integer(1)),
            ("complete", Data::Bool(false)),
            (
                "steps",
                Data::List(vec![
                    Data::map([
                        ("ok", Data::Bool(true)),
                        ("state_changed", Data::Bool(true)),
                        ("view_changed", Data::Bool(true)),
                        ("effects", Data::List(vec![])),
                    ]),
                    Data::map([("ok", Data::Bool(false)), ("error", Data::from("replay")),]),
                ]),
            ),
        ])
    );
    assert!(cap.replay().unwrap().matches);
    assert!(run(&ws, &cap, &["advance", "advance", "publish"]).complete());
}

#[test]
fn later_targets_must_still_be_unique_enabled_and_local() {
    let (ws, cap) = project(FLOW);
    for (id, error) in [
        ("gone", CaptureError::Missing),
        ("publish", CaptureError::Unsupported),
        ("duplicate", CaptureError::Unsupported),
        ("copy", CaptureError::Unsupported),
        ("remote", CaptureError::Unsupported),
        ("forged", CaptureError::Unsupported),
    ] {
        let preview = run(&ws, &cap, &["advance", id, "advance"]);
        assert_eq!(preview.steps, [changed(&[]), Err(error)], "{id}");
    }
    let removed = run(&ws, &cap, &["advance", "advance", "advance"]);
    assert_eq!(removed.steps, [
        changed(&[]),
        changed(&[]),
        Err(CaptureError::Missing)
    ]);
}

#[test]
fn permission_revision_pick_and_worker_result_are_independent_guards() {
    let (mut ws, mut cap) = project(FLOW);
    let targets = [target("advance")];
    let revision = cap.revision().to_owned();
    for scope in [
        ActionScope {
            permission: ActionPermission::Read,
            ..OPERATE
        },
        ActionScope {
            namespace: Some("other"),
            ..OPERATE
        },
    ] {
        assert_eq!(
            cap.prepare_interaction_replay(&ws, GRANT, scope, &revision, &targets)
                .err(),
            Some(CaptureError::Denied)
        );
    }
    let other = CaptureGrant {
        owner: "other",
        inputs: &[],
    };
    assert_eq!(
        cap.prepare_interaction_replay(&ws, other, OPERATE, &revision, &targets)
            .err(),
        Some(CaptureError::Denied)
    );
    assert_eq!(
        cap.prepare_interaction_replay(&ws, GRANT, OPERATE, "old", &targets)
            .err(),
        Some(CaptureError::Stale)
    );
    cap.picked_action = Some(target("fail"));
    assert_eq!(
        prepare(&ws, &cap, &["advance"]).err(),
        Some(CaptureError::Denied)
    );
    cap.picked_action = Some(target("advance"));
    let job = prepare(&ws, &cap, &["advance"]).unwrap();
    let second = ws.capture_component(SHELL, &revision, GRANT).unwrap();
    let result = job.run().unwrap();
    assert_eq!(
        result.check_current(&second, &ws, GRANT, OPERATE),
        Err(CaptureError::Stale)
    );
    let pending = prepare(&ws, &cap, &["advance"]).unwrap();
    ws.invoke_action(SHELL, OPERATE, &targets[0], &revision)
        .unwrap();
    assert_eq!(
        prepare(&ws, &cap, &["advance"]).err(),
        Some(CaptureError::Stale)
    );
    let historical = pending.run().unwrap();
    assert!(historical.complete());
    assert_eq!(
        historical.check_current(&cap, &ws, GRANT, OPERATE),
        Err(CaptureError::Stale)
    );
}

#[test]
fn incompatible_baseline_never_reaches_update() {
    let source = r#"
        local live = false
        return mod {
            init = function() live = true return {} end,
            update = function() error("private-update") end,
            view = function()
                return ui.button {
                    "same", msg = live and "live" or "fresh",
                    semantic = { action = "private.step", id = "advance" },
                }
            end,
        }
    "#;
    let (ws, cap) = project(source);
    assert!(!cap.replay().unwrap().matches);
    assert_eq!(
        prepare(&ws, &cap, &["advance"]).unwrap().run().err(),
        Some(CaptureError::Replay)
    );
}

#[test]
fn retained_app_reads_are_checked_before_redraw_and_effect_reporting() {
    let source = r#"
        local saved
        return mod {
            init = function() return { n = 0 } end,
            update = function(state)
                state.n += 1
                if state.n == 1 then
                    assert(saved.dark == false)
                else
                    -- update-only read
                    return state, { { to = "provider:private", msg = "private" } }
                end
            end,
            view = function(state, app)
                saved = saved or app
                assert(app.dark == false)
                return ui.button {
                    tostring(state.n), msg = "next",
                    semantic = { action = "private.step", id = "advance" },
                }
            end,
        }
    "#;
    for read in [
        "state.secret = saved.uncaptured or 'private-fallback'",
        "for _ in saved do break end",
    ] {
        let (mut ws, _) = project(&source.replace("-- update-only read", read));
        ws.set_host("uncaptured", Data::from("private-live-value"));
        let rev = ws.component_revision(SHELL, GRANT).unwrap();
        let cap = ws.capture_component(SHELL, &rev, GRANT).unwrap();
        let result = run(&ws, &cap, &["advance", "advance", "advance"]);
        assert_eq!(result.steps, [changed(&[]), Err(CaptureError::Unsupported)]);
        assert!(!result.complete());
        assert!(!format!("{:?}", result.summary()).contains("private"));
        assert!(ws.take_outbox().is_empty());
        assert!(cap.replay().unwrap().matches);
    }
}

#[test]
fn new_reads_broken_views_and_draw_mutation_fail_the_step() {
    for (body, error) in [
        ("local _ = app.uncaptured", CaptureError::Unsupported),
        (
            "return ui.column { { type = 'private-broken' } }",
            CaptureError::Replay,
        ),
        ("state.n += 10", CaptureError::Unsupported),
    ] {
        let source = FLOW.replace("-- after-update-check", body);
        let (ws, cap) = project(&source);
        let preview = run(&ws, &cap, &["advance", "advance"]);
        assert_eq!(preview.steps, [Err(error)], "{body}");
        assert!(cap.replay().unwrap().matches);
    }
}

#[test]
fn step_target_payload_and_effect_limits_are_enforced() {
    let (ws, cap) = project(FLOW);
    assert_eq!(prepare(&ws, &cap, &[]).err(), Some(CaptureError::Missing));
    assert_eq!(
        prepare(&ws, &cap, &vec!["advance"; MAX_STEPS + 1]).err(),
        Some(CaptureError::Limit)
    );
    let long = "z".repeat(4096);
    assert_eq!(
        prepare(&ws, &cap, &["advance", &long, &long]).err(),
        Some(CaptureError::Limit)
    );
    assert_eq!(
        prepare(&ws, &cap, &["advance", "bad\0id"]).err(),
        Some(CaptureError::Unsupported)
    );
    for body in [
        format!(
            "return state, {{ {{ to = 'provider:private', msg = string.rep('x', {MAX_PAYLOAD_BYTES}) }} }}"
        ),
        format!(
            "return state, table.create({}, {{ to = 'provider:private', msg = 'x' }})",
            MAX_EFFECTS + 1
        ),
    ] {
        let source = FLOW.replace("-- update-budget-check", &body);
        let (ws, cap) = project(&source);
        let preview = run(&ws, &cap, &["advance", "advance"]);
        assert_eq!(preview.steps, [Err(CaptureError::Limit)]);
        assert!(cap.replay().unwrap().matches);
    }
}

#[test]
fn aggregate_effect_budget_cannot_be_reset_between_steps() {
    let body = format!(
        "return state, table.create({}, {{ to = 'provider:private', msg = 'x' }})",
        MAX_EFFECTS / 2 + 1
    );
    let source = FLOW.replace("-- update-budget-check", &body);
    let (ws, cap) = project(&source);
    let preview = run(&ws, &cap, &["advance", "advance", "publish"]);
    assert!(!preview.complete());
    assert_eq!(preview.steps.len(), 2);
    assert_eq!(
        preview.steps[0].as_ref().unwrap().effects.len(),
        MAX_EFFECTS / 2 + 1
    );
    assert_eq!(preview.steps[1], Err(CaptureError::Limit));
}

#[test]
fn stateful_component_uses_frozen_props_and_library_after_files_are_gone() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("components")).unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"local counter = use "counter"
        return mod {
            view = function() return counter { id = "one", delta = 3 } end,
        }"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("components/counter.luau"),
        r#"return component {
            init = function() return { n = 0 } end,
            update = function(state, msg, props)
                assert(msg == state.n + props.delta)
                state.n = msg
            end,
            build = function(props, state)
                return ui.row {
                    semantic = { action = "private.step", id = "advance" },
                    msg = state.n + props.delta,
                    ui.text(tostring(state.n)),
                }
            end,
        }"#,
    )
    .unwrap();
    let ws = Workspace::open(dir.path(), false);
    let owner = "shell/counter#one";
    let grant = CaptureGrant { owner, inputs: &[] };
    let rev = ws.component_revision(owner, grant).unwrap();
    let cap = ws.capture_component(owner, &rev, grant).unwrap();
    let job = cap
        .prepare_interaction_replay(&ws, grant, OPERATE, &rev, &[
            target("advance"),
            target("advance"),
        ])
        .unwrap();
    drop(ws);
    dir.close().unwrap();
    let result = thread::spawn(move || job.run()).join().unwrap().unwrap();
    assert_eq!(result.steps, [changed(&[]), changed(&[])]);
    assert!(cap.replay().unwrap().matches);
}
