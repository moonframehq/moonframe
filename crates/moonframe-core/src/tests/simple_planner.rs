//! Mount the guarded activity in Simple and exercise the actions and fields
//! in the actual rendered nodes. The native provider has its own file tests.
use {
    super::{
        plugin_packages::{Opened, data, simple, tell, words},
        *,
    },
    crate::Input,
    serde_json::{Value, json},
};

const FULL: &str = "planner#shown";
const PROVIDER: &str = "provider:planner";
const TODAY: &str = "2026-11-02";
const NEXT: &str = "2026-11-03";

fn snapshot(items: Value) -> Value {
    let days: Vec<_> = (2..=8)
        .zip(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"])
        .map(|(n, weekday)| {
            json!({
                "id": format!("2026-11-{n:02}"), "day": n.to_string(), "weekday": weekday,
                "today": n == 2, "short_date": format!("Nov {n}")
            })
        })
        .collect();
    let month: Vec<_> = (1..=30)
        .map(|n| {
            json!({
                "id": format!("2026-11-{n:02}"), "day": n.to_string(), "today": n == 2
            })
        })
        .collect();
    let mut cells: Vec<_> = (26..=31)
        .map(|n| {
            json!({
                "id":format!("2026-10-{n}"), "day": n.to_string(), "outside": true
            })
        })
        .collect();
    cells.extend(month);
    cells.extend((1..=6).map(|n| {
        json!({
            "id":format!("2026-12-{n:02}"), "day": n.to_string(), "outside": true
        })
    }));
    let weeks: Vec<_> = cells.chunks(7).collect();
    json!({
        "planner": {
            "today": TODAY, "selected": TODAY, "title": "Today", "subtitle": "2026. November 2.",
            "quick_dates": { "today": TODAY, "tomorrow": NEXT },
            "days": days, "day_details": days, "week_history": days, "now_hour": 9,
            "month": { "title": "November 2026", "weeks": weeks },
            "items": items,
        }
    })
}

fn drawn(ws: &Workspace) -> String {
    ws.view_tree(FULL, &|_| true, &|_, _| None).unwrap().lines()
}

fn asks(ws: &mut Workspace) -> Vec<Data> {
    ws.take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "planner")
        .map(|(_, from, msg)| {
            assert_eq!(from, FULL);
            msg
        })
        .collect()
}

fn opened() -> Opened {
    let (user, mut ws) = simple("planner");
    assert!(ws.slot(FULL).is_none());
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/planner");
    assert!(ws.plugin_turned_on(&folder));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(asks(&mut ws), [data(json!({"watch":true}))]);
    assert!(drawn(&ws).contains("Opening Planner"));
    tell(
        &mut ws,
        PROVIDER,
        FULL,
        snapshot(json!([
            {"id":"e", "kind":"event", "date":TODAY, "time":"9:30", "start_hour":9.5, "end_hour":10.5, "title":"Standup"},
            {"id":"t", "kind":"task", "date":TODAY, "title":"Return books", "recurrence":"weekly"},
            {"id":"i", "kind":"task", "title":"Fix shelf"},
            {"id":"n", "kind":"note", "title":"Book list", "body":"Emma"},
            {"id":"h", "kind":"task", "title":"Practice", "habit":true, "goal":4, "progress":2, "done_dates":[TODAY]},
        ])),
    );
    (user, ws)
}

fn control<T>(node: &Node, find: &impl Fn(&Node) -> Option<T>) -> Option<T> {
    find(node).or_else(|| match node {
        Node::Stack(stack) => stack.children.iter().find_map(|node| control(node, find)),
        Node::List(list) => list.rows.iter().find_map(|node| control(node, find)),
        Node::Panel(panel) => panel.children.iter().find_map(|node| control(node, find)),
        Node::Popover(popover) if popover.open => control(&popover.content, find),
        Node::Popover(popover) => popover.anchor.iter().find_map(|node| control(node, find)),
        _ => None,
    })
}

fn click(ws: &mut Workspace, expected: Value) {
    let msg = data(expected);
    let action = control(ws.slot(FULL).unwrap().view().unwrap(), &|node| {
        let action = match node {
            Node::Button(b) if !b.disabled => b.action.as_ref()?,
            Node::Stack(s) => s.action.as_ref()?,
            _ => return None,
        };
        matches!(action, Action::Send { msg: found, .. } if *found == msg).then(|| action.clone())
    })
    .unwrap_or_else(|| panic!("no {msg:?} in {}", words(ws, FULL)));
    ws.dispatch(FULL, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn type_in(ws: &mut Workspace, id: &str, text: &str, submit: bool) {
    let field = control(ws.slot(FULL).unwrap().view().unwrap(), &|node| {
        let Node::Input(input) = node else {
            return None;
        };
        (input.id.as_deref() == Some(id)).then(|| input.clone())
    })
    .unwrap_or_else(|| panic!("no field {id} in {}", words(ws, FULL)));
    let send = |ws: &mut Workspace, message: &Data| {
        ws.send(FULL, FULL, Input::message(message, text));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    };
    send(ws, field.change.as_ref().unwrap());
    if submit {
        send(ws, field.submit.as_ref().unwrap());
    }
}

#[test]
fn only_the_guarded_activity_reads_and_drives_the_planner() {
    let (_user, mut ws) = opened();
    let page = drawn(&ws);
    assert!(
        page.contains("Return books") && page.contains("Standup"),
        "{page}"
    );
    assert!(!page.contains("Fix shelf") && !page.contains("Emma"));
    assert!(!words(&ws, "planner").contains("Return books"));
    for from in ["window-1#shown", "other", "window-1#shown/planner#shown"] {
        ws.send(from, FULL, data(json!({"toggle":"t"})));
        ws.send(from, FULL, data(snapshot(json!([]))));
        assert!(asks(&mut ws).is_empty());
        assert_eq!(drawn(&ws), page);
    }
    click(&mut ws, json!({"toggle":"t"}));
    assert_eq!(asks(&mut ws), [data(json!({"toggle":"t"}))]);
}

#[test]
fn capture_and_schedule_an_inbox_task_then_change_its_status() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"page":"inbox"}));
    assert!(drawn(&ws).contains("Fix shelf"));
    type_in(&mut ws, "plan-inbox", "Cut wood", true);
    click(&mut ws, json!({"schedule":"i", "date":TODAY}));
    assert_eq!(asks(&mut ws), [
        data(json!({"add":"Cut wood","inbox":true})),
        data(json!({"update":"i","date":TODAY})),
    ]);
    click(&mut ws, json!({"inspect":"i"}));
    click(&mut ws, json!("pick"));
    click(&mut ws, json!({"date":NEXT}));
    click(&mut ws, json!({"status":"important"}));
    click(&mut ws, json!({"recurrence":"monthly"}));
    click(&mut ws, json!("save"));
    assert_eq!(asks(&mut ws), [
        data(
            json!({"update":"i","title":"Fix shelf","body":"","date":NEXT,"time":"","state":"important","recurrence":"monthly"})
        ),
        data(json!({"select":NEXT})),
    ]);
}

#[test]
fn invalid_times_keep_the_event_draft_then_save_a_timed_repetition() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"new":"event"}));
    type_in(&mut ws, "plan-title", "Pairing", false);
    type_in(&mut ws, "plan-time", "24:30", false);
    click(&mut ws, json!("save"));
    assert!(drawn(&ws).contains("24-hour"));
    assert!(asks(&mut ws).is_empty());
    type_in(&mut ws, "plan-time", "8:45", false);
    type_in(&mut ws, "plan-duration", "45", false);
    click(&mut ws, json!({"recurrence":"weekly"}));
    click(&mut ws, json!("save"));
    assert_eq!(asks(&mut ws), [data(json!({
        "add":"Pairing", "kind":"event", "body":"", "date":TODAY,
        "time":"08:45", "duration":45, "recurrence":"weekly"
    }))]);
}

#[test]
fn calendar_opens_days_and_events_and_only_accepts_its_own_drops() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"page":"calendar"}));
    let month = drawn(&ws);
    assert!(
        month.contains("November 2026") && month.contains("Standup"),
        "{month}"
    );
    click(&mut ws, json!({"month":1}));
    assert_eq!(asks(&mut ws), [data(json!({"month":1}))]);
    click(&mut ws, json!({"inspect":"e"}));
    type_in(&mut ws, "plan-title", "Planning", false);
    click(&mut ws, json!("save"));
    assert_eq!(asks(&mut ws), [data(json!({
        "update":"e","title":"Planning","time":"09:30","date":TODAY,"duration":60,"recurrence":"none","body":""
    }))]);
    let drop = |from: &str| json!({"cal_move":NEXT,"phase":"drop","carry":{"event":"e"},"from":from,"y":0.5});
    tell(&mut ws, FULL, FULL, drop("window-1#shown"));
    assert!(asks(&mut ws).is_empty());
    tell(&mut ws, FULL, FULL, drop(FULL));
    click(&mut ws, json!({"calendar_mode":"week"}));
    tell(&mut ws, FULL, FULL, drop(FULL));
    click(&mut ws, json!({"agenda":NEXT}));
    assert_eq!(asks(&mut ws), [
        data(json!({"update":"e","date":NEXT})),
        data(json!({"update":"e","date":NEXT,"time":"14:00"})),
        data(json!({"select":NEXT})),
    ]);
}

#[test]
fn a_long_note_has_short_agenda_and_notes_previews_but_a_complete_editor() {
    let (_user, mut ws) = opened();
    let body = format!("Reading {} appendix", "本".repeat(6500));
    tell(
        &mut ws,
        PROVIDER,
        FULL,
        snapshot(json!([
            {"id":"long","kind":"note","title":"Books","body":body,"date":TODAY}
        ])),
    );
    assert!(drawn(&ws).contains("Reading 本"));
    click(&mut ws, json!({"page":"notes"}));
    type_in(&mut ws, "plan-notes", "appendix", false);
    assert!(drawn(&ws).contains("Reading 本"));
    click(&mut ws, json!({"inspect":"long"}));
    let full = control(ws.slot(FULL).unwrap().view().unwrap(), &|node| {
        let Node::Input(input) = node else {
            return None;
        };
        (input.id.as_deref() == Some("plan-body"))
            .then(|| input.value.as_deref() == Some(body.as_str()))
    });
    assert_eq!(full, Some(true));
}

#[test]
fn notes_are_searchable_and_delete_needs_confirmation() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"page":"notes"}));
    type_in(&mut ws, "plan-notes", "nomatch", false);
    assert!(!drawn(&ws).contains("Book list"));
    type_in(&mut ws, "plan-notes", "emma", false);
    click(&mut ws, json!({"inspect":"n"}));
    type_in(&mut ws, "plan-body", "Emma\nPersuasion", false);
    click(&mut ws, json!("save"));
    assert_eq!(asks(&mut ws), [data(
        json!({"update":"n","title":"Book list","body":"Emma\nPersuasion","date":""})
    )]);
    click(&mut ws, json!({"inspect":"n"}));
    click(&mut ws, json!("delete"));
    assert!(asks(&mut ws).is_empty());
    click(&mut ws, json!("delete"));
    assert_eq!(asks(&mut ws), [data(json!({"remove":"n"}))]);
}

#[test]
fn daily_habits_have_goals_and_checkins() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"page":"habits"}));
    type_in(&mut ws, "new-habit", "Walk", true);
    click(&mut ws, json!({"habit_step":"h","delta":1}));
    click(&mut ws, json!({"habit_checkin":"h","date":TODAY}));
    click(&mut ws, json!({"inspect":"h"}));
    type_in(&mut ws, "plan-goal", "6", false);
    click(&mut ws, json!("save"));
    assert_eq!(asks(&mut ws), [
        data(json!({"add":"Walk","habit":true,"goal":1,"date":""})),
        data(json!({"habit_step":"h","delta":1})),
        data(json!({"habit_checkin":"h","date":TODAY})),
        data(json!({"update":"h","title":"Practice","body":"","date":"","habit":true,"goal":6})),
    ]);
}

#[test]
fn switch_days_create_a_dated_note_and_retry_a_failed_save() {
    let (_user, mut ws) = opened();
    click(&mut ws, json!({"select":NEXT}));
    assert_eq!(asks(&mut ws), [data(json!({"select":NEXT}))]);
    let mut snapshot = snapshot(json!([]));
    snapshot["planner"]["selected"] = json!(NEXT);
    snapshot["planner"]["title"] = json!("Tuesday");
    tell(&mut ws, PROVIDER, FULL, snapshot.clone());
    assert!(drawn(&ws).contains("Tuesday"));
    click(&mut ws, json!({"new":"note"}));
    type_in(&mut ws, "plan-body", "Poetry", false);
    type_in(&mut ws, "plan-title", "Reading", true);
    assert_eq!(asks(&mut ws), [data(json!({
        "add":"Reading","kind":"note","date":NEXT,"body":"Poetry"
    }))]);
    snapshot["unsaved"] = json!(true);
    tell(&mut ws, PROVIDER, FULL, snapshot.clone());
    click(&mut ws, json!("retry"));
    assert_eq!(asks(&mut ws), [data(json!({"retry":true}))]);
    snapshot["unsaved"] = json!(false);
    tell(&mut ws, PROVIDER, FULL, snapshot);
    assert!(!drawn(&ws).contains("Retry save"));
}

#[test]
fn a_long_inbox_materializes_the_requested_range_only() {
    let (_user, mut ws) = opened();
    let items: Vec<_> = (0..250)
        .map(|n| {
            json!({
                "id":format!("i{n}"),"kind":"task","title":format!("Entry {n}"),
            })
        })
        .collect();
    tell(&mut ws, PROVIDER, FULL, snapshot(items.into()));
    click(&mut ws, json!({"page":"inbox"}));
    let range = crate::ListWindow {
        start: 130,
        len: 20,
    };
    ws.set_list_window(FULL, "plan-rows-inbox", range);
    let shown = control(ws.slot(FULL).unwrap().view().unwrap(), &|node| match node {
        Node::List(list) => Some((list.start, list.rows.len())),
        _ => None,
    });
    assert_eq!(shown, Some((range.start, range.len)));
}

#[test]
#[ignore = "timing samples for a busy planner"]
fn activity_cost() {
    let (_user, mut ws) = opened();
    let items: Vec<_> = (0..250)
        .map(|n| {
            json!({
                "id":format!("i{n}"),"kind":"task","title":format!("Plan {n}"),
                "date":if n < 15 { TODAY.to_owned() } else { format!("2026-11-{:02}", 3 + n % 28) }, "done":false,
            })
        })
        .collect();
    tell(&mut ws, PROVIDER, FULL, snapshot(items.into()));
    for page in ["agenda", "calendar"] {
        let mut samples = Vec::new();
        for _ in 0..40 {
            tell(&mut ws, FULL, FULL, json!({"page":"notes"}));
            let start = std::time::Instant::now();
            tell(&mut ws, FULL, FULL, json!({"page":page}));
            samples.push(start.elapsed());
        }
        samples.sort();
        eprintln!(
            "{page} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
    }
}
