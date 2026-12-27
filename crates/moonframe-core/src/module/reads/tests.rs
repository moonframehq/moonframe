use {
    super::plan,
    crate::{CaptureError, CaptureGrant, Data, Node, SHELL, ViewCause, Workspace},
    std::{fs, time::Instant},
};

const VIEW: &str = r#"return mod {
    view = function(_, app)
        return ui.text(app.feed and app.feed.user.name or "waiting")
    end,
}"#;

fn open(source: &str) -> Workspace {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn feed(name: &str, noise: i64, extra: usize) -> Data {
    let mut map = (0..extra)
        .map(|i| (format!("pad{i}"), Data::Integer(0)))
        .collect::<std::collections::BTreeMap<_, _>>();
    map.insert("clock".into(), Data::Integer(noise));
    map.insert(
        "user".into(),
        Data::map([("name", Data::from(name)), ("age", Data::Integer(noise))]),
    );
    Data::Map(map)
}

fn text(ws: &Workspace) -> &str {
    let Some(Node::Text(label)) = ws.slot(SHELL).unwrap().view() else {
        panic!("{:?}", ws.problems())
    };
    &label.text
}

#[test]
fn skips_siblings_and_refreshes_nested_fields_across_eager_and_proxy_maps() {
    let mut ws = open(VIEW);
    assert_eq!(text(&ws), "waiting");
    assert_eq!(ws.set_host("feed", feed("one", 1, 0)), 1);
    let grant = CaptureGrant {
        owner: SHELL,
        inputs: &["feed"],
    };
    ws.component_revision(SHELL, grant).unwrap();
    for (n, extra) in [0, 80, 81, 0].into_iter().enumerate() {
        assert_eq!(ws.set_host("feed", feed("one", n as i64 + 2, extra)), 0);
        assert_eq!(text(&ws), "one");
        assert!(ws.wanted_providers().unwrap().contains("feed"));
    }
    assert_eq!(
        ws.component_revision(SHELL, grant),
        Err(CaptureError::Stale)
    );
    assert_eq!(ws.set_host("feed", feed("two", 6, 80)), 1);
    assert!(
        matches!(ws.slot(SHELL).unwrap().view_cause(), Some(ViewCause::App {key, ..}) if key == "feed")
    );
    assert_eq!(text(&ws), "two");
    assert_eq!(ws.set_host("feed", feed("two", 7, 80)), 0);
    ws.clear_host("feed", None);
    assert_eq!(text(&ws), "waiting");
    assert_eq!(ws.set_host("feed", feed("three", 8, 0)), 1);
    assert_eq!(text(&ws), "three");
}

#[test]
fn actual_lens_reads_control_which_keys_are_dependencies() {
    let mut ws = open(
        r#"return mod {view = function(_, app)
        local feed = app.feed
        return ui.text(feed and feed.user.name or app.other and app.other.label or "waiting")
    end}"#,
    );
    assert_eq!(
        ws.set_host("other", Data::map([("label", Data::from("initial"))])),
        1
    );
    assert_eq!(text(&ws), "initial");
    assert_eq!(ws.set_host("feed", feed("active", 1, 0)), 1);
    assert_eq!(ws.set_host("feed", feed("active", 2, 0)), 0);
    assert!(!ws.wanted_providers().unwrap().contains("other"));
    assert_eq!(
        ws.set_host("other", Data::map([("label", Data::from("later"))])),
        0
    );
    ws.clear_host("feed", None);
    assert_eq!(text(&ws), "later");
}

#[test]
fn iteration_missing_escaped_and_retained_values_keep_whole_keys() {
    for body in [
        "for k, v in app.feed do return ui.text(k) end",
        "return ui.text(app.feed.missing or app.feed.user.name)",
        "return ui.text(tostring(app.feed) .. app.feed.user.name)",
        "local f = app.feed; return ui.text(tostring(f) .. f.user.name)",
        "return ui.text(tostring(app.feed.user) .. app.feed.user.name)",
        "return ui.button { app.feed.user.name, msg = app.feed }",
        "local f = app.feed; return ui.button { f.user.name, msg = f }",
        "return ui.text(app.feed.user.name .. tostring(app.feed['clock']))",
        "return ui.list { id='rows', count=100, row_height=20, row=function(i) return ui.text(app.feed.user.name .. app.feed.clock) end }",
    ] {
        let mut ws = open(&format!(
            "return mod {{ view = function(_, app) if not app.feed then return ui.text('waiting') end {body} end }}"
        ));
        for i in 1..=2 {
            assert_eq!(ws.set_host("feed", feed("stable", i, 80)), 1, "{body}");
            assert!(ws.problems().is_empty(), "{body}: {:?}", ws.problems());
        }
    }
}

#[test]
fn limits_and_non_scalar_leaves_fall_back() {
    let mut ws = open(VIEW);
    let long = "x".repeat(1025);
    assert_eq!(ws.set_host("feed", feed(&long, 1, 0)), 1);
    assert_eq!(ws.set_host("feed", feed(&long, 2, 0)), 1);
    for expr in [
        "app.feed.a.b.c.d.e.f.g".to_owned(),
        ["app.feed.user.name"; 17].join(" .. "),
    ] {
        assert!(
            plan::analyze(&format!(
                "return mod {{view=function(_,app) return ui.text({expr}) end}}"
            ))
            .is_none()
        );
    }
    let mut ws = open(
        "return mod {view=function(_,app) return ui.text(app.feed and tostring(app.feed.user) .. app.feed.user.name or 'waiting') end}",
    );
    assert_eq!(ws.set_host("feed", feed("same", 0, 0)), 1);
    assert_eq!(ws.set_host("feed", feed("same", 1, 0)), 1);
}

#[test]
#[ignore = "timed synthetic replay, run with --ignored --nocapture"]
fn sibling_replay() {
    const N: i64 = 2000;
    for extra in [0, 80] {
        for changed in [false, true] {
            // The same view with a renamed parameter exercises the normal
            // whole-key path. Alternate order to reduce scheduling bias.
            let mut workspaces = [open(&VIEW.replace("app", "env")), open(VIEW)];
            let mut times = [Vec::new(), Vec::new()];
            for ws in &mut workspaces {
                ws.set_host("feed", feed("one", 0, extra));
            }
            for round in 0..7 {
                for offset in 0..2 {
                    let arm = (round as usize + offset) % 2;
                    let ws = &mut workspaces[arm];
                    let inputs = (1..=N)
                        .map(|i| {
                            let label = if changed && i % 2 == 1 {
                                "two"
                            } else {
                                "one"
                            };
                            feed(label, round * N + i, extra)
                        })
                        .collect::<Vec<_>>();
                    let start = Instant::now();
                    let draws = inputs
                        .into_iter()
                        .map(|data| ws.set_host("feed", data))
                        .sum::<usize>();
                    times[arm].push(start.elapsed().as_nanos() / N as u128);
                    assert_eq!(
                        draws,
                        if changed || arm == 0 {
                            N as usize
                        } else {
                            0
                        }
                    );
                    assert_eq!(text(ws), "one");
                }
            }
            for (arm, samples) in times.iter_mut().enumerate() {
                samples.sort_unstable();
                eprintln!(
                    "pad={extra} changed={changed} refined={} ns/publish={samples:?}",
                    arm == 1
                );
            }
        }
    }
}

#[test]
fn lazy_map_tracks_only_the_active_branch_and_replaces_it_on_switch() {
    let mut ws = open(
        r#"return mod {view = function(_, app)
        return ui.text(if not app.feed then "waiting" elseif app.feed.left then app.feed.a else app.feed.b)
    end}"#,
    );
    let publish = |ws: &mut Workspace, left, a: &str, b: &str| {
        let Data::Map(mut data) = feed("", 0, 80) else {
            unreachable!()
        };
        data.insert("left".into(), Data::Bool(left));
        data.insert("a".into(), Data::from(a));
        data.insert("b".into(), Data::from(b));
        ws.set_host("feed", Data::Map(data))
    };
    assert_eq!(publish(&mut ws, true, "a", "b"), 1);
    assert_eq!(publish(&mut ws, true, "a", "c"), 0);
    assert_eq!(text(&ws), "a");
    assert_eq!(publish(&mut ws, false, "a", "c"), 1);
    assert_eq!(text(&ws), "c");
    assert_eq!(publish(&mut ws, false, "d", "c"), 0);
    assert_eq!(publish(&mut ws, false, "d", "e"), 1);
    assert_eq!(text(&ws), "e");
}

#[test]
fn missing_field_appearance_type_change_and_disappearance_rebuild() {
    let mut ws = open(
        r#"return mod {view=function(_,app)
        if not app.feed then return ui.text("waiting") end
        return ui.text(tostring(app.feed.label or "absent"))
    end}"#,
    );
    let publish = |ws: &mut Workspace, label: Data, clock| {
        ws.set_host(
            "feed",
            Data::map([("label", label), ("clock", Data::Integer(clock))]),
        )
    };
    assert_eq!(publish(&mut ws, Data::Nil, 0), 1);
    assert_eq!(publish(&mut ws, Data::Nil, 1), 1);
    assert_eq!(text(&ws), "absent");
    assert_eq!(publish(&mut ws, Data::Integer(1), 2), 1);
    assert_eq!(publish(&mut ws, Data::Integer(1), 3), 0);
    assert_eq!(publish(&mut ws, Data::from("1"), 4), 1);
    assert_eq!(text(&ws), "1");
    assert_eq!(publish(&mut ws, Data::Nil, 5), 1);
    assert_eq!(text(&ws), "absent");
}

#[test]
fn writes_and_ambiguous_source_never_refine() {
    for body in [
        "app.feed.x = 1 return ui.text(app.feed.user.name)",
        "return ui.text(`{app.feed.clock}` .. app.feed.user.name)",
        "return ui.text([[app.feed.clock]] .. app.feed.user.name)",
        "return ui.text(app.feed.user.name .. tostring(app))",
        "return ui.text(app.feed.user.name .. tostring(#app.feed and 1))",
        "local x = app.feed; return ui.text(x.user.name .. tostring(x))",
        "return ui.text(app.feed.user.name .. tostring(pairs(app.feed)))",
        "return ui.text(app.feed.user.name .. tostring(function() return app.feed end))",
    ] {
        let source = format!("return mod {{view=function(_,app) {body} end}}");
        assert!(plan::analyze(&source).is_none(), "{body}");
    }
}

#[test]
fn newly_visible_row_observes_the_latest_captured_sibling() {
    let mut ws = open(
        r#"return mod {view=function(_, app)
        local feed = app.feed
        if not feed then return ui.text("waiting") end
        return ui.list {id="rows", count=200, row_height=20,
            row=function(i)
                return ui.text(if i <= 64 then feed.user.name else tostring(feed.clock))
            end}
    end}"#,
    );
    assert_eq!(ws.set_host("feed", feed("same", 1, 80)), 1);
    assert_eq!(ws.set_host("feed", feed("same", 2, 80)), 1);
    let before = ws.views_run();
    assert!(ws.set_list_window(SHELL, "rows", crate::ListWindow { start: 100, len: 1 }));
    assert_eq!(ws.views_run(), before);
    let Some(Node::List(list)) = ws.slot(SHELL).unwrap().view() else {
        panic!("{:?}", ws.problems())
    };
    assert!(matches!(&list.rows[0], Node::Text(label) if label.text=="2"));
}

/// What came before a window was there to show it is drawn once, not once for
/// each provider, and a module that hears one of them still does.
#[test]
fn what_came_before_the_window_is_drawn_at_once() {
    let mut ws = open(
        r#"return mod {
        subscribe = { "provider/a" },
        update = function() return { heard = "heard" } end,
        view = function(state, app)
            return ui.text(`{app.a} {app.b} {state and state.heard}`)
        end}"#,
    );
    let before = ws.views_run();
    ws.set_hosts([
        ("a".to_owned(), Data::from("one"), None),
        ("b".to_owned(), Data::from("two"), None),
    ]);
    assert_eq!(ws.views_run(), before + 1, "{:?}", ws.problems());
    let Some(Node::Text(label)) = ws.slot(SHELL).unwrap().view() else {
        panic!("{:?}", ws.problems())
    };
    assert_eq!(label.text, "one two heard");
    assert_eq!(ws.host_value("a"), Some(&Data::from("one")));
}

/// The limit on what one action sets off is each provider's, not all theirs.
#[test]
fn every_provider_that_came_before_the_window_is_heard() {
    let mut ws = open(
        r#"local topics = {}
        for index = 1, 100 do table.insert(topics, `provider/p{index}`) end
        return mod {
        subscribe = topics,
        init = function() return { heard = 0 } end,
        update = function(state) state.heard += 1 end,
        view = function(state) return ui.text(`{state.heard}`) end}"#,
    );
    let before = ws.views_run();
    ws.set_hosts((1..=100).map(|index| (format!("p{index}"), Data::from("one"), None)));
    assert_eq!(ws.views_run(), before + 1, "{:?}", ws.problems());
    let Some(Node::Text(label)) = ws.slot(SHELL).unwrap().view() else {
        panic!("{:?}", ws.problems())
    };
    assert_eq!(label.text, "100", "{:?}", ws.problems());
}
