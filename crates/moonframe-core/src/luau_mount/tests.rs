//! Budgets and isolation of `ui.luau` components, run on a worker of their
//! own so each test sees only its outcomes.

use {
    super::{
        MAX_DATA, MAX_NODES,
        worker::{Job, MAX_RUNNING, Outcome, Worker},
    },
    crate::{Data, Node, Stylesheet},
    std::sync::mpsc::{self, Receiver},
};

const KEY: &str = "notes/luau:main";

/// A worker with `source` loaded at [`KEY`], and what it said.
fn load(source: &str) -> (Worker, Receiver<Outcome>) {
    let mut worker = Worker::default();
    let (reply, outcomes) = mpsc::channel();
    worker.handle(Job::Load {
        group: 0,
        key: KEY.to_owned(),
        run: 1,
        source: source.into(),
        sheet: Box::new(Stylesheet::default()),
        reply,
        waker: None,
    });
    (worker, outcomes)
}

fn click(worker: &mut Worker, msg: &str) {
    worker.handle(Job::Message {
        group: 0,
        key: KEY.to_owned(),
        msg: msg.into(),
        by_person: true,
    });
}

/// The last view or problem it reported.
fn drawn(outcomes: &Receiver<Outcome>) -> Result<Node, String> {
    outcomes
        .try_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Drawn { tree, .. } => Some(tree.map(|tree| *tree)),
            _ => None,
        })
        .last()
        .expect("it drew")
}

fn text(node: &Node) -> &str {
    match node {
        Node::Text(text) => &text.text,
        other => panic!("not a text: {other:?}"),
    }
}

/// A component whose view is `body`, which may use `state` and `app`.
fn viewing(body: &str) -> String {
    format!("return mod {{ view = function(state, app) {body} end }}")
}

const COUNTER: &str = r#"
return mod {
  init = function() return { n = 0 } end,
  update = function(state, msg)
    if msg == "add" then state.n += 1 end
    if msg == "share" then return state, { send "parent" { n = state.n } } end
    if msg == "elsewhere" then return state, { send "shell" "hi", send "provider:git" "x" } end
    if msg == "big" then return state, { send "parent" (string.rep("x", 9000)) } end
    return state
  end,
  view = function(state) return ui.text(tostring(state.n)) end,
}
"#;

#[test]
fn a_component_draws_and_hears_its_controls() {
    let (mut worker, outcomes) = load(COUNTER);
    assert_eq!(text(&drawn(&outcomes).unwrap()), "0");
    click(&mut worker, "add");
    click(&mut worker, "add");
    assert_eq!(text(&drawn(&outcomes).unwrap()), "2");
}

#[test]
fn only_a_send_to_parent_leaves_and_only_one_per_click() {
    let (mut worker, outcomes) = load(COUNTER);
    let sent = |outcomes: &Receiver<Outcome>| -> Vec<Data> {
        outcomes
            .try_iter()
            .filter_map(|outcome| match outcome {
                Outcome::Sent { data, .. } => Some(data),
                _ => None,
            })
            .collect()
    };
    click(&mut worker, "add");
    click(&mut worker, "share");
    assert_eq!(sent(&outcomes), [Data::map([("n", Data::Integer(1))])]);
    click(&mut worker, "elsewhere");
    assert!(
        sent(&outcomes).is_empty(),
        "no other mod or provider hears it"
    );
    click(&mut worker, "big");
    assert!(
        sent(&outcomes).is_empty(),
        "over {MAX_DATA} bytes is dropped"
    );
}

#[test]
fn an_endless_loop_runs_out_of_its_smaller_budget() {
    let (_, outcomes) = load(&viewing("while true do end"));
    let error = drawn(&outcomes).unwrap_err();
    assert!(error.contains("ran out of instructions"), "{error}");
    // A loop a mod could run is too long here: 1,000,000 steps.
    let (_, outcomes) = load(&viewing(
        "local n = 0 for i = 1, 1000000 do n += i end return ui.text(tostring(n))",
    ));
    assert!(drawn(&outcomes).is_err());
}

#[test]
fn memory_past_its_budget_fails_the_component() {
    let (_, outcomes) = load(&viewing(
        r#"local t = {} for i = 1, 64 do t[i] = string.rep("x", 65536) .. i end return ui.text("kept")"#,
    ));
    let error = drawn(&outcomes).unwrap_err();
    assert!(error.contains("memory"), "{error}");
}

#[test]
fn a_view_past_its_element_budget_is_refused() {
    let (_, outcomes) = load(&viewing(&format!(
        "local rows = {{}} for i = 1, {} do rows[i] = ui.text(tostring(i)) end return ui.column(rows)",
        MAX_NODES + 1
    )));
    let error = drawn(&outcomes).unwrap_err();
    assert!(error.contains(&format!("more than {MAX_NODES}")), "{error}");
}

#[test]
fn a_view_naming_one_long_text_many_times_is_refused_while_read() {
    // 300 copies of 400 KB would be 120 MB in Rust, from 400 KB in Luau.
    let (_, outcomes) = load(&viewing(
        r#"local s = string.rep("x", 400000) local rows = {} for i = 1, 300 do rows[i] = ui.markdown(s) end return ui.column(rows)"#,
    ));
    let error = drawn(&outcomes).unwrap_err();
    assert!(error.contains("bytes of text"), "{error}");
    // One copy is within it.
    let (_, outcomes) = load(&viewing(
        r#"return ui.column { ui.markdown(string.rep("x", 400000)) }"#,
    ));
    assert!(drawn(&outcomes).is_ok());
}

#[test]
fn every_place_a_long_text_is_named_counts() {
    // As a class, as a refused key quoted in its error, and deep in a
    // message: each copy counts, wherever the reader would make it.
    for element in [
        "ui.text { s, class = s }",
        "ui.text { s, [s] = 1 }",
        "ui.button { s, msg = { deep = { s } } }",
    ] {
        let (_, outcomes) = load(&viewing(&format!(
            r#"local s = string.rep("x", 4000) local rows = {{}} for i = 1, 300 do rows[i] = {element} end return ui.column(rows)"#
        )));
        let error = drawn(&outcomes).unwrap_err();
        assert!(error.contains("bytes of text"), "{element}: {error}");
    }
    // A table that names itself is walked only as far as the budget.
    let (_, outcomes) = load(&viewing(
        r#"local t = ui.text "x" t.loop = t return ui.column { t }"#,
    ));
    assert!(drawn(&outcomes).is_err());
}

#[test]
fn an_input_cannot_be_a_browsers_address_bar() {
    let (_, outcomes) = load(&viewing(
        r#"return ui.input { browser = "main", to = "host", value = "https://example.com" }"#,
    ));
    let error = drawn(&outcomes).unwrap_err();
    assert!(error.contains("address bar"), "{error}");
}

/// Nothing it draws may send without the person using it: a field's focus,
/// blur, caret or scroll, or a stack's end, would pass for a control used.
#[test]
fn nothing_it_draws_sends_on_its_own() {
    for body in [
        r#"ui.input { focus = true, change = "typed" }"#,
        r#"ui.input { blur = "left" }"#,
        r#"ui.input { select = "moved" }"#,
        r#"ui.input { multiline = true, scrolled = "scrolled" }"#,
        r#"ui.column { scroll = true, at_end = "end", ui.text "x" }"#,
        r#"ui.column { scroll = true, measure = "laid out", ui.text "x" }"#,
        r#"ui.column { outside = "clicked elsewhere", ui.text "x" }"#,
        r#"ui.column { wheel = "turned", ui.text "x" }"#,
        r#"ui.column { hover = true, pointer = "pressed", ui.text "x" }"#,
        r##"ui.markdown { "# A", outline = "headings" }"##,
        r##"ui.markdown { "# A", section = "reading" }"##,
        r##"ui.markdown { "# A", find = "A", found = "found" }"##,
        r##"ui.markdown { "# A", scroll = true, scrolled = "scrolled" }"##,
        r#"ui.overlay { open = true, content = ui.text "over everything" }"#,
        r#"ui.popover { open = true, keys = { escape = "esc" }, content = ui.text "b", ui.text "a" }"#,
        r#"ui.popover { open = true, content = ui.button { label = "Looks like the page", msg = "go" }, ui.text "a" }"#,
    ] {
        let (_, outcomes) = load(&viewing(&format!("return {body}")));
        let error = drawn(&outcomes).unwrap_err();
        assert!(
            error.contains("sends without the person"),
            "{body}: {error}"
        );
    }
    // A field the person types in, and a button, are fine.
    let (_, outcomes) = load(&viewing(
        r#"return ui.column { ui.input { change = "typed", submit = "sent" }, ui.button { label = "Go", msg = "go" } }"#,
    ));
    assert!(drawn(&outcomes).is_ok());
}

#[test]
fn it_sees_no_app_data_and_no_way_to_load_code() {
    let (_, outcomes) = load(&viewing(
        r#"return ui.text(table.concat({ tostring(next(app)), type(require), type(loadstring), type(os), type(io), type(getfenv) }, ","))"#,
    ));
    assert_eq!(text(&drawn(&outcomes).unwrap()), "nil,nil,nil,nil,nil,nil");
}

#[test]
fn elements_that_reach_past_it_are_refused() {
    for element in [
        r#"ui.terminal { id = "sh" }"#,
        r#"ui.browser { url = "https://example.com" }"#,
        r#"ui.mount "shell""#,
        r#"ui.view { name = "diagram" }"#,
        r#"ui.luau { source = "return mod { view = function() end }" }"#,
        r#"ui.image { src = "a.png" }"#,
        r#"ui.list { count = 3, row = function(i) return ui.text(tostring(i)) end }"#,
    ] {
        let (_, outcomes) = load(&viewing(&format!("return ui.column {{ {element} }}")));
        let error = drawn(&outcomes).unwrap_err();
        // A list's row builder is refused before the reader would call it.
        assert!(
            error.contains("cannot draw") || error.contains("no functions"),
            "{element}: {error}"
        );
    }
}

#[test]
fn a_failing_update_shows_its_error_and_stops_it() {
    let (mut worker, outcomes) = load(
        r#"return mod { update = function() error("boom") end, view = function() return ui.text("ok") end }"#,
    );
    assert!(drawn(&outcomes).is_ok());
    click(&mut worker, "go");
    assert!(drawn(&outcomes).unwrap_err().contains("boom"));
    assert_eq!(worker.running(), 0);
}

#[test]
fn loading_past_the_limit_pauses_the_oldest() {
    let mut worker = Worker::default();
    let (reply, outcomes) = mpsc::channel();
    for n in 0..=MAX_RUNNING {
        worker.handle(Job::Load {
            group: 0,
            key: format!("notes/luau:{n}"),
            run: 1,
            source: COUNTER.into(),
            sheet: Box::new(Stylesheet::default()),
            reply: reply.clone(),
            waker: None,
        });
    }
    assert_eq!(worker.running(), MAX_RUNNING);
    let paused: Vec<String> = outcomes
        .try_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Paused { key, .. } => Some(key),
            _ => None,
        })
        .collect();
    assert_eq!(paused, ["notes/luau:0"]);
    worker.handle(Job::Forget { group: 0 });
    assert_eq!(worker.running(), 0);
}

#[test]
fn what_init_sends_its_parent_leaves_as_it_loads() {
    let (_, outcomes) = load(
        r#"return mod {
          init = function() return {}, { send "parent" { watch = "books" }, send "parent" "second", send "shell" "x" } end,
          view = function() return ui.text("ok") end,
        }"#,
    );
    let sent: Vec<(Data, bool)> = outcomes
        .try_iter()
        .filter_map(|outcome| match outcome {
            Outcome::Sent {
                data, by_person, ..
            } => Some((data, by_person)),
            _ => None,
        })
        .collect();
    // Nobody pressed anything: it is not the person's.
    assert_eq!(sent, [(Data::map([("watch", Data::from("books"))]), false)]);
}
