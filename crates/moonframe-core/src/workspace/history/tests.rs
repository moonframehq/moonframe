use {
    super::{
        CAPACITY,
        causal::{Origin, Step, Timeline},
    },
    crate::{
        Acting, Action, ActionError, ActionPermission, ActionScope, Data, SHELL, ViewAct,
        Workspace,
        perf::{ProviderInput, ProviderRevision},
    },
    std::{fs, time::Instant},
};

const READ: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Read,
};
const PAGE: &str = r#"return mod {
    subscribe = {"provider/private_feed"},
    init = function() return { private_counter = 0, secret = "private_state" } end,
    update = function(state, msg)
        state.private_counter += 1
        if msg == "private_click" then
            return state, {{to="shell",msg="branch"}, {to="shell",msg="sibling"}}
        elseif msg == "branch" then
            return state, {{to="provider:private_feed",msg="private_body"}}
        elseif type(msg) == "table" then
            return state, {{to="shell",msg="finish"}}
        end
    end,
    view = function(state, app)
        return ui.button { tostring(state.private_counter), msg="private_click",
            semantic={action="open", id="private_id"} }
    end,
}"#;

fn workspace(source: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn input(n: u64) -> ProviderInput {
    ProviderInput {
        worker: Some(std::thread::current().id()),
        dispatch: n.try_into().ok(),
        revision: ProviderRevision {
            request: n,
            generation: n + 1,
        },
    }
}

fn revision(ws: &Workspace) -> String {
    ws.view_actions(SHELL, READ).unwrap().revision
}

fn timeline(ws: &Workspace) -> Timeline {
    ws.causal_history(SHELL, READ, &revision(ws))
        .unwrap()
        .unwrap()
}

fn click(ws: &mut Workspace) {
    let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None).unwrap();
    let button = tree.nodes.iter().find(|n| n.semantic.is_some()).unwrap();
    let Acting::Send { owner, action } = ws
        .view_act(SHELL, &|_| true, &button.reference, &ViewAct::Click)
        .unwrap()
    else {
        panic!("expected button");
    };
    ws.dispatch(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn actual_control_branch_request_subscriber_and_two_builds() {
    let (_dir, mut ws) = workspace(PAGE);
    let before = ws.views_run();
    let initial = revision(&ws);
    assert_eq!(ws.causal_history(SHELL, READ, &initial), Ok(None));
    assert!(ws.trace_view(SHELL, true));
    assert!(timeline(&ws).steps.is_empty());
    assert_eq!(ws.views_run(), before);
    click(&mut ws);
    let first = revision(&ws);
    let token = ws.outbox_cause(0).unwrap();
    assert_eq!(ws.take_outbox(), [(
        "private_feed".into(),
        SHELL.into(),
        Data::from("private_body")
    )]);
    assert!(ws.outbox_cause(0).is_none());
    assert_eq!(
        ws.set_host_input_from("private_feed", Data::from("private_result"), input(5), &[
            token
        ]),
        1
    );
    assert_eq!(
        ws.causal_history(SHELL, READ, &first),
        Err(ActionError::Stale)
    );
    let report = timeline(&ws);
    assert!(!format!("{report:?}").contains("private"));
    let [
        Step::Update {
            id: root,
            origin: Origin::Control,
            batch,
            ..
        },
        Step::Update {
            id: branch,
            origin: Origin::Update(a),
            batch: b,
            ..
        },
        Step::Update {
            origin: Origin::Update(c),
            batch: d,
            ..
        },
        Step::Request {
            id: request,
            origin: Origin::Update(e),
        },
        Step::Draw {
            revision: Some(r1),
            batch: Some(f),
            update_count: 3,
            changed_keys: Some(1),
            ..
        },
        Step::Update {
            id: result,
            origin: Origin::Provider(source),
            batch: g,
            ..
        },
        Step::Update {
            origin: Origin::Update(h),
            batch: i,
            ..
        },
        Step::Draw {
            revision: Some(r2),
            batch: Some(j),
            update_count: 2,
            changed_keys: Some(1),
            ..
        },
    ] = report.steps.as_slice()
    else {
        panic!("{report:?}");
    };
    assert_eq!([root, root, branch, result], [a, c, e, h]);
    assert_eq!([batch, batch, batch, g, g], [b, d, f, i, j]);
    assert_ne!(batch, g);
    assert_eq!(source.request, Some(*request));
    assert_eq!(source.input, Some(input(5)));
    assert_eq!(*r1, first);
    assert_eq!(*r2, revision(&ws));
    assert!(ws.trace_view(SHELL, false));
    assert!(ws.trace.upgrade().is_none());
    assert_eq!(ws.views_run(), before + 2);
}

#[test]
fn missing_ambiguous_and_restarted_trace_never_guess() {
    let (_dir, mut ws) = workspace(PAGE);
    ws.trace_view(SHELL, true);
    click(&mut ws);
    click(&mut ws);
    let one = ws.outbox_cause(0).unwrap();
    let two = ws.outbox_cause(1).unwrap();
    ws.take_outbox();
    let check = |ws: &Workspace| {
        let report = timeline(ws);
        let last = report
            .steps
            .iter()
            .rev()
            .find_map(|s| match s {
                Step::Update {
                    origin: Origin::Provider(result),
                    ..
                } => Some(result),
                _ => None,
            })
            .unwrap();
        assert_eq!(last.request, None);
    };
    ws.set_host_input_from("private_feed", Data::from("a"), input(3), &[one, two]);
    check(&ws);
    ws.set_host_input("private_feed", Data::from("b"), Some(input(3)));
    check(&ws);
    ws.trace_view(SHELL, true);
    ws.set_host_input_from("private_feed", Data::from("c"), input(3), &[one]);
    check(&ws);
    ws.send(SHELL, SHELL, Data::from("other"));
    assert!(matches!(
        timeline(&ws).steps.iter().rev().nth(1),
        Some(Step::Update {
            origin: Origin::Unknown,
            ..
        })
    ));
}

#[test]
fn direct_send_keeps_request_and_result_without_inventing_an_actor() {
    let (_dir, mut ws) = workspace(PAGE);
    let before = ws.views_run();
    ws.send(SHELL, "provider:private_feed", Data::from("untraced"));
    ws.trace_view(SHELL, true);
    ws.send(
        SHELL,
        "provider:private_feed",
        Data::from("private_request"),
    );
    assert_eq!(ws.views_run(), before);
    assert!(ws.outbox_cause(0).is_none());
    let token = ws.outbox_cause(1).unwrap();
    let report = timeline(&ws);
    let [
        Step::Request {
            id,
            origin: Origin::Unknown,
        },
    ] = report.steps.as_slice()
    else {
        panic!("{report:?}");
    };
    assert_eq!(ws.take_outbox()[1].2, Data::from("private_request"));
    assert!(ws.outbox_cause(1).is_none());
    ws.set_host_input_from("private_feed", Data::from("private_result"), input(7), &[
        token,
    ]);
    let linked = timeline(&ws);
    assert!(matches!(
        linked.steps.get(1),
        Some(Step::Update { origin: Origin::Provider(source), .. })
            if source.request == Some(*id) && source.input == Some(input(7))
    ));
}

#[test]
fn changed_key_counts_recover_after_two_complete_snapshots() {
    let (_dir, mut ws) = workspace(
        r#"return mod {
        init = function() return { n = 0 } end,
        update = function(state, msg)
            if msg == "grow" then state.large = table.create(5000, 1)
            elseif msg == "shrink" then state.large = nil
            elseif msg == "change" then state.n += 1 end
        end,
        view = function(state) return ui.text(tostring(state.n)) end,
    }"#,
    );
    ws.trace_view(SHELL, true);
    for msg in ["grow", "shrink", "change", "noop"] {
        ws.send(SHELL, SHELL, Data::from(msg));
    }
    let counts: Vec<_> = timeline(&ws)
        .steps
        .into_iter()
        .filter_map(|step| match step {
            Step::Draw { changed_keys, .. } => Some(changed_keys),
            _ => None,
        })
        .collect();
    assert_eq!(counts, [None, None, Some(1), Some(0)]);
    let summary = ws.shell().redraw_summary(false).unwrap();
    assert!(summary.state_diff_incomplete);
    assert_eq!(summary.unchanged_updates, 1);
}

#[test]
fn direct_provider_cache_miss_equal_data_and_eviction() {
    let (_dir, mut ws) = workspace(
        r#"return mod {
        update=function(state) return state, {{to="provider:feed", msg="private"}} end,
        view=function(_, app) return ui.text(app.feed or app.other or "empty") end,
    }"#,
    );
    ws.trace_view(SHELL, true);
    let send = |ws: &mut Workspace| {
        ws.dispatch(SHELL, &Action::Send {
            to: None,
            msg: Data::from("go"),
        });
        let token = ws.outbox_cause(0).unwrap();
        ws.take_outbox();
        token
    };
    let first = send(&mut ws);
    ws.set_host_input_from("other", Data::from("a"), input(1), &[first]);
    assert!(
        matches!(timeline(&ws).steps.last(), Some(Step::Draw { provider: Some(p), .. }) if p.request.is_none())
    );
    let second = send(&mut ws);
    ws.set_host_input_from("feed", Data::from("b"), input(2), &[second]);
    let report = timeline(&ws);
    let Some(Step::Request { id, .. }) = report.steps.iter().rev().nth(2) else {
        panic!("{report:?}")
    };
    assert!(
        matches!(report.steps.last(), Some(Step::Draw { provider: Some(p), batch:None, changed_keys:None, .. }) if p.request == Some(*id) && p.input == Some(input(2)))
    );
    assert_eq!(
        ws.set_host_input("feed", Data::from("b"), Some(input(3))),
        0
    );
    assert_eq!(timeline(&ws), report);
    for _ in 0..CAPACITY {
        send(&mut ws);
    }
    ws.set_host_input_from("feed", Data::from("c"), input(4), &[first]);
    let report = timeline(&ws);
    assert!(report.truncated);
    assert_eq!(report.steps.len(), CAPACITY);
    assert!(
        matches!(report.steps.last(), Some(Step::Draw { provider: Some(p), .. }) if p.request.is_none())
    );
}

#[test]
fn same_name_remount_drops_history_and_rejects_old_revision_and_request() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod {
        view=function(_, app) return ui.column { not app.hide and ui.mount {"page",id="one"} } end
    }"#,
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("mods/page")).unwrap();
    fs::write(
        dir.path().join("mods/page/main.luau"),
        PAGE.replace("to=\"shell\"", "to=\"page#one\""),
    )
    .unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    let owner = "page#one";
    ws.trace_view(SHELL, true);
    assert!(ws.trace_view(owner, true));
    ws.dispatch(owner, &Action::Send {
        to: None,
        msg: Data::from("private_click"),
    });
    let token = ws.outbox_cause(0).unwrap();
    ws.take_outbox();
    let old = ws.view_actions(owner, READ).unwrap().revision;
    ws.set_host("hide", Data::Bool(true));
    assert_eq!(
        ws.causal_history(owner, READ, &old),
        Err(ActionError::Missing)
    );
    ws.set_host("hide", Data::Bool(false));
    assert!(ws.trace_view(owner, true));
    assert_eq!(
        ws.causal_history(owner, READ, &old),
        Err(ActionError::Stale)
    );
    ws.set_host_input_from("private_feed", Data::Integer(1), input(1), &[token]);
    let rev = ws.view_actions(owner, READ).unwrap().revision;
    let denied = ActionScope {
        namespace: Some("other"),
        ..READ
    };
    assert_eq!(
        ws.causal_history(owner, denied, &rev),
        Err(ActionError::Unauthorized)
    );
    let report = ws.causal_history(owner, READ, &rev).unwrap().unwrap();
    assert!(
        matches!(report.steps.first(), Some(Step::Update { origin: Origin::Provider(p), .. }) if p.request.is_none())
    );
}

#[test]
#[ignore = "headless dispatch overhead"]
fn history_cost() {
    let (_dir, mut ws) = workspace(PAGE);
    let action = Action::Send {
        to: None,
        msg: Data::from("private_click"),
    };
    for enabled in [false, true] {
        ws.trace_view(SHELL, enabled);
        let mut medians = Vec::new();
        for _ in 0..11 {
            let now = Instant::now();
            for _ in 0..200 {
                ws.dispatch(SHELL, &action);
                std::hint::black_box(ws.take_outbox());
            }
            medians.push(now.elapsed().as_secs_f64() * 1e6 / 200.);
        }
        medians.sort_by(f64::total_cmp);
        println!("three_updates_us traced={enabled} {:.2}", medians[5]);
    }
    let rev = revision(&ws);
    assert_eq!(timeline(&ws).steps.len(), CAPACITY);
    let start = Instant::now();
    for _ in 0..2000 {
        std::hint::black_box(ws.causal_history(SHELL, READ, &rev).unwrap());
    }
    println!(
        "full_query_us {:.2}",
        start.elapsed().as_secs_f64() * 1e6 / 2000.
    );
}

#[test]
fn evicted_root_is_unknown_even_when_its_children_survive() {
    let (_dir, mut ws) = workspace(PAGE);
    ws.trace_view(SHELL, true);
    click(&mut ws);
    ws.take_outbox();
    // Five initial events, followed by pairs. Evict only the control.
    for _ in 0..(CAPACITY - 4) / 2 {
        ws.send(SHELL, SHELL, Data::from("other"));
    }
    let report = timeline(&ws);
    assert!(report.truncated);
    assert!(matches!(
        report.steps.first(),
        Some(Step::Update {
            origin: Origin::Unknown,
            ..
        })
    ));
}

#[test]
fn failed_update_cannot_contaminate_next_state_diff() {
    let (_dir, mut ws) = workspace(
        r#"return mod {
        init=function() return {n=0} end,
        update=function(s,msg)
            s.n += 1
            if msg=="fail" then error("private_failure") end
        end,
        view=function(s) return ui.text(tostring(s.n)) end,
    }"#,
    );
    ws.trace_view(SHELL, true);
    for msg in ["fail", "ok", "ok"] {
        ws.send(SHELL, SHELL, Data::from(msg));
    }
    let report = timeline(&ws);
    assert!(
        matches!(report.steps.as_slice(), [
            Step::Update {
                succeeded: false,
                ..
            },
            Step::Draw {
                changed_keys: None,
                ..
            },
            Step::Update {
                succeeded: true,
                ..
            },
            Step::Draw {
                changed_keys: None,
                ..
            },
            Step::Update {
                succeeded: true,
                ..
            },
            Step::Draw {
                changed_keys: Some(1),
                ..
            },
        ]),
        "{report:?}"
    );
}

#[test]
fn forwarded_topic_keeps_parent_but_other_instances_cannot_borrow_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods/page")).unwrap();
    let source = r#"return mod {
        subscribe={"fanout"},
        update=function(state,msg)
            if msg=="go" then return state, {{to="topic:fanout",msg="private"}} end
        end,
        view=function() return ui.text "view" end,
    }"#;
    fs::write(dir.path().join("main.luau"), source).unwrap();
    fs::write(dir.path().join("mods/page/main.luau"), source).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.trace_view(SHELL, true);
    ws.trace_view("page", true);
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: Data::from("go"),
    });
    let shell = timeline(&ws);
    assert!(
        matches!(shell.steps.as_slice(), [
        Step::Update { id, origin:Origin::Control,.. },
        Step::Update { origin: Origin::Update(parent), .. },
        Step::Draw {update_count:2, .. },
    ] if id == parent),
        "{shell:?}"
    );
    let rev = ws.view_actions("page", READ).unwrap().revision;
    let peer = ws.causal_history("page", READ, &rev).unwrap().unwrap();
    assert!(matches!(
        peer.steps.first(),
        Some(Step::Update {
            origin: Origin::Unknown,
            ..
        })
    ));
}

#[test]
fn construction_needs_a_retained_draw_in_this_session_and_current_revision() {
    use super::causal::Renderer;
    let (_dir, mut ws) = workspace(PAGE);
    assert!(ws.causal_frame(Renderer::Gpui).is_none());
    assert!(ws.trace_view(SHELL, true));
    let before = ws.views_run();
    let observe = |ws: &Workspace, renderer| {
        let frame = ws.causal_frame(renderer).unwrap();
        ws.slot(SHELL).unwrap().record_frame(&frame);
    };
    observe(&ws, Renderer::Rune);
    assert_eq!(
        ws.causal_construction(SHELL, READ, &revision(&ws)),
        Ok(None)
    );
    assert_eq!(ws.views_run(), before);
    for renderer in [Renderer::Gpui, Renderer::Rune] {
        let old = revision(&ws);
        click(&mut ws);
        let current = revision(&ws);
        assert_eq!(
            ws.causal_construction(SHELL, READ, &old),
            Err(ActionError::Stale)
        );
        assert_eq!(ws.causal_construction(SHELL, READ, &current), Ok(None));
        let before = ws.views_run();
        observe(&ws, renderer);
        let denied = ActionScope {
            namespace: Some("other"),
            ..READ
        };
        assert_eq!(
            ws.causal_construction(SHELL, denied, &current),
            Err(ActionError::Unauthorized)
        );
        assert!(
            matches!(ws.causal_construction(SHELL, READ, &current), Ok(Some((seen,_))) if seen == renderer)
        );
        assert_eq!(ws.views_run(), before);
    }
    let earlier = ws.causal_frame(Renderer::Gpui).unwrap();
    observe(&ws, Renderer::Rune);
    let latest = ws.causal_construction(SHELL, READ, &revision(&ws)).unwrap();
    ws.slot(SHELL).unwrap().record_frame(&earlier);
    assert_eq!(
        ws.causal_construction(SHELL, READ, &revision(&ws)),
        Ok(latest)
    );
    assert!(ws.trace_view(SHELL, false));
    assert_eq!(
        ws.causal_construction(SHELL, READ, &revision(&ws)),
        Ok(None)
    );
}

#[test]
fn sparse_causal_drain_preserves_positions_and_does_not_keep_tracing_alive() {
    let (_dir, mut ws) = workspace(PAGE);
    click(&mut ws);
    assert!(ws.trace_view(SHELL, true));
    click(&mut ws);
    let mut items = ws.take_causal_outbox();
    assert!(ws.outbox_cause(1).is_none());
    assert!(items.next().unwrap().3.is_none());
    assert!(items.next().unwrap().3.is_some());
    assert!(items.next().is_none());
    assert!(ws.trace_view(SHELL, false));
    assert!(ws.causal_frame(super::causal::Renderer::Rune).is_none());
}

#[test]
#[ignore = "interleaved host drain and renderer construction overhead"]
fn causal_route_cost() {
    use {super::causal::Renderer, std::hint::black_box};
    let (_dir, mut ws) = workspace(PAGE);
    let action = Action::Send {
        to: None,
        msg: Data::from("private_click"),
    };
    for enabled in [false, true] {
        ws.trace_view(SHELL, enabled);
        let mut rounds = [Vec::new(), Vec::new()];
        for round in 0..11 {
            for index in [round % 2, 1 - round % 2] {
                let start = Instant::now();
                for _ in 0..200 {
                    ws.dispatch(SHELL, &action);
                    if index == 0 {
                        for message in ws.take_outbox() {
                            black_box(message);
                        }
                    } else {
                        for message in ws.take_causal_outbox() {
                            black_box(message);
                        }
                        if let Some(frame) = ws.causal_frame(Renderer::Gpui) {
                            ws.slot(SHELL).unwrap().record_frame(&frame);
                        }
                    }
                }
                rounds[index].push(start.elapsed().as_secs_f64() * 1e6 / 200.);
            }
        }
        for times in &mut rounds {
            times.sort_by(f64::total_cmp);
        }
        println!(
            "dispatch_drain_us traced={enabled} before={:.2} after={:.2}",
            rounds[0][5], rounds[1][5]
        );
    }
}
