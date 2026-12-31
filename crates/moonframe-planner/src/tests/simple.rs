//! Run the bundled manifest against a temporary planner, including a real
//! mount in the Simple shell. No test touches the person's profile.
use {
    super::*,
    moonframe_core::{AppLayer, Roots, Workspace},
    moonframe_providers::{Kind, Manifest, Start},
};

const SHOWN: &str = "planner#shown";

fn plugin() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/planner")
}

fn settings() -> Value {
    let manifest = Manifest::load("planner", &plugin().join("providers/planner")).unwrap();
    assert_eq!(manifest.kind, Kind::Native);
    assert_eq!(manifest.start, Start::OnDemand);
    assert_eq!(manifest.settings["readers"], json!([SHOWN]));
    assert_eq!(manifest.settings["writers"], json!([SHOWN]));
    manifest.settings
}

fn start(file: &Path, settings: Value) -> (Provider, Handle, Seen) {
    let seen: Seen = Arc::default();
    let events = Arc::clone(&seen);
    let host = Handle::new(
        "planner",
        Path::new("."),
        message(settings),
        Arc::new(move |event| events.lock().unwrap().push(event)),
    );
    let mut provider = provider(file);
    provider.start(&host).unwrap();
    (provider, host, seen)
}

fn replies(seen: &Seen) -> Vec<Value> {
    seen.lock()
        .unwrap()
        .iter()
        .filter_map(|event| {
            let Event::Sent { to, msg, .. } = event else {
                return None;
            };
            assert_eq!(to, SHOWN);
            Some(to_json(msg))
        })
        .collect()
}

#[test]
fn snapshots_are_private_and_other_windows_cannot_even_move_the_selection() {
    let temp = tempdir().unwrap();
    let file = temp.path().join("planner.json");
    let (mut p, host, seen) = start(&file, settings());
    assert!(!p.needs_tick());
    assert!(replies(&seen).is_empty());
    p.receive(&host, SHOWN, message(json!({"watch":true})));
    p.receive(
        &host,
        SHOWN,
        message(json!({"add":"Private","kind":"note","body":"Personal"})),
    );
    let before = replies(&seen);
    assert_eq!(
        before.last().unwrap()["planner"]["items"][0]["body"],
        "Personal"
    );
    for attacker in [
        "planner",
        "window-1#shown",
        "other/planner#shown",
        "planner#shown/child",
        "planner#shown2",
        "shell",
    ] {
        for action in [
            json!({"watch":true,"to":SHOWN}),
            json!({"add":"forged"}),
            json!({"remove":"i1"}),
            json!({"shift":1}),
            json!({"update":"i1","body":"changed"}),
        ] {
            p.receive(&host, attacker, message(action));
        }
    }
    assert_eq!(replies(&seen), before);
    assert_eq!(published(&seen), [json!({"available":true})]);
    // Remount and restart both receive the original saved note.
    p.receive(&host, SHOWN, message(json!({"watch":true})));
    assert_eq!(replies(&seen).len(), before.len() + 1);
    let (mut again, host, seen) = start(&file, settings());
    again.receive(&host, SHOWN, message(json!({"watch":true})));
    let reply = &replies(&seen)[0];
    assert_eq!(reply["planner"]["items"][0]["body"], "Personal");
    assert_eq!(reply["planner"]["items"][1], Value::Null);
    assert_eq!(published(&seen), [json!({"available":true})]);
}

#[test]
fn closing_one_window_keeps_the_other_planner_subscription() {
    let temp = tempdir().unwrap();
    let (mut provider, ..) = start(&temp.path().join("planner.json"), settings());
    let private = provider.private.as_mut().unwrap();
    let first = Some(1).into();
    let second = Some(2).into();
    assert!(private.watch(first, SHOWN));
    assert!(private.watch(second, SHOWN));
    private.unwatch(first, "");
    assert!(!private.idle());
    private.unwatch(second, "planner#shown/planner-presence#screen");
    assert!(private.idle());
}

#[test]
fn partial_settings_never_fall_back_to_daybook_permissions() {
    for settings in [
        json!({"readers":[SHOWN]}),
        json!({"readers":true}),
        json!({"writers":[]}),
    ] {
        let temp = tempdir().unwrap();
        let file = temp.path().join("planner.json");
        let (mut p, host, seen) = start(&file, settings.clone());
        let before = fs::read(&file).unwrap();
        p.receive(&host, SHOWN, message(json!({"watch":true,"add":"forged"})));
        p.receive(&host, SHOWN, message(json!({"add":"forged"})));
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(published(&seen), [json!({"available":true})]);
        assert_eq!(!replies(&seen).is_empty(), settings["readers"].is_array());
    }
}

#[test]
fn failed_saves_are_visible_and_retry_writes_the_in_memory_edits() {
    let temp = tempdir().unwrap();
    let file = temp.path().join("planner.json");
    let (mut p, host, seen) = start(&file, settings());
    p.receive(&host, SHOWN, message(json!({"watch":true})));
    let blocked = temp.path().join("planner.json.tmp");
    fs::create_dir(&blocked).unwrap();
    p.receive(&host, SHOWN, message(json!({"add":"Keep me"})));
    assert_eq!(replies(&seen).last().unwrap()["unsaved"], true);
    fs::remove_dir(blocked).unwrap();
    p.receive(&host, SHOWN, message(json!({"retry":true})));
    assert_eq!(replies(&seen).last().unwrap()["unsaved"], false);
    assert_eq!(
        store::load(&file, date("2026-01-01"), false)["items"][0]["title"],
        "Keep me"
    );
}

#[test]
fn recurring_items_advance_from_the_due_date_and_remember_the_monthly_anchor() {
    let today = date("2028-01-01");
    let (_dir, mut p) = with_items(json!([]));
    for (kind, rule, next) in [
        ("event", "monthly", "2028-02-29"),
        ("task", "weekly", "2028-02-07"),
        ("task", "daily", "2028-02-01"),
    ] {
        assert!(p.receive(
            &json!({"add":rule,"kind":kind,"date":"2028-01-31","time":"09:00","recurrence":rule}),
            today
        ));
        let id = p.items().last().unwrap()["id"].clone();
        assert!(p.receive(&json!({"toggle":id}), today));
        let item = p.items().last().unwrap();
        assert_eq!(item["date"], next);
        assert_eq!(item["done"], false);
        assert_eq!(item["time"], "09:00");
    }
    store::save(&p.file, &p.store).unwrap();
    let mut p = Planner::open(p.file, today);
    p.receive(
        &json!({"update":"i10","title":"Meeting","date":"2028-02-29","recurrence":"monthly"}),
        today,
    );
    p.receive(&json!({"toggle":"i10"}), today);
    assert_eq!(p.store["items"][0]["date"], "2028-03-31");
    p.receive(&json!({"update":"i10","date":"2028-04-12"}), today);
    p.receive(&json!({"toggle":"i10"}), today);
    assert_eq!(p.store["items"][0]["date"], "2028-05-12");
    p.receive(&json!({"update":"i10","recurrence":"none"}), today);
    p.receive(&json!({"toggle":"i10"}), today);
    assert_eq!(p.store["items"][0]["done"], true);
    p.receive(&json!({"update":"i11","date":""}), today);
    assert!(p.store["items"][1].get("recurrence").is_none());
}

#[test]
fn daily_goals_recompute_completion_without_losing_other_days() {
    let today = date("2026-10-31");
    let (_dir, mut p) = with_items(json!([]));
    p.receive(
        &json!({"add":"Practice","habit":true,"goal":5,"date":""}),
        today,
    );
    p.receive(&json!({"habit_checkin":"i10","date":"2026-10-30"}), today);
    p.receive(&json!({"habit_step":"i10","delta":3}), today);
    p.receive(&json!({"update":"i10","goal":3}), today);
    let shown = p.published(at("2026-10-31 10:00"));
    assert_eq!(item(&shown, "i10")["streak"], 2);
    p.receive(&json!({"update":"i10","goal":4}), today);
    let shown = p.published(at("2026-10-31 10:00"));
    assert_eq!(item(&shown, "i10")["done"], false);
    assert_eq!(item(&shown, "i10")["progress"], 3);
    assert_eq!(item(&shown, "i10")["done_dates"], json!(["2026-10-30"]));
}

#[test]
fn opening_the_activity_starts_the_private_exchange() {
    let temp = tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut ws = Workspace::open(
        Roots::profile(
            root.join("app"),
            [root.join("examples/projects"), plugin()],
            Some(AppLayer {
                path: root.join("apps/simple"),
                keep: Vec::new(),
            }),
            None,
            temp.path().join("user"),
        ),
        false,
    );
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "planner"));
    assert!(ws.plugin_turned_on(&plugin()));
    let file = temp.path().join("planner.json");
    let (mut p, host, seen) = start(&file, settings());
    let exchange = |ws: &mut Workspace, provider: &mut Provider| {
        for (to, from, msg) in ws.take_outbox() {
            if to == "planner" {
                assert_eq!(from, SHOWN);
                provider.receive(&host, &from, msg);
            }
        }
        for event in seen.lock().unwrap().drain(..) {
            match event {
                Event::Published { data, .. } => {
                    assert_eq!(to_json(&data), json!({"available":true}));
                    ws.set_host("planner", data);
                },
                Event::Sent { to, msg, .. } => ws.send("provider:planner", &to, msg),
                _ => panic!("unexpected planner event"),
            }
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        ws.view_tree(SHOWN, &|_| true, &|_, _| None)
            .unwrap()
            .lines()
    };
    let initial = exchange(&mut ws, &mut p);
    assert!(initial.contains("Nothing scheduled"), "{initial}");
    ws.send(
        SHOWN,
        SHOWN,
        message(json!({"capture":true,"value":"Private task"})),
    );
    let updated = exchange(&mut ws, &mut p);
    assert!(updated.contains("Private task"), "{updated}");
    assert!(fs::read_to_string(file).unwrap().contains("Private task"));
    assert!(p.needs_tick());
    ws.send("shell", "shell", message(json!({"activity":false})));
    for (to, from, msg) in ws.take_outbox() {
        if to == "planner" {
            assert_eq!(from, "planner#shown/planner-presence#screen");
            p.receive(&host, &from, msg);
        }
    }
    assert!(!p.needs_tick());
    assert_eq!(p.next_tick(), None);
}

#[test]
fn private_refresh_waits_for_due_items_and_rolls_today_at_midnight() {
    let (_dir, mut planner) = with_items(json!([
        {"id":"i","kind":"task","date":"2026-11-02","time":"11:30"},
        {"id":"h","kind":"task","habit":true,"done_dates":["2026-10-01","2026-11-02"]}
    ]));
    let mut private = private::Private::default();
    let local = |text| at(text).and_local_timezone(Local).single().unwrap();
    let first = private.snapshot(&mut planner, local("2026-11-02 11:00"));
    assert_eq!(item(&first, "h")["done_dates"], json!(["2026-11-02"]));
    assert_eq!(item(&first, "i")["due"], false);
    let wait = private.next_tick().unwrap();
    assert!((1790..=1800).contains(&wait.as_secs()));
    let due = private.snapshot(&mut planner, local("2026-11-02 11:30"));
    assert_eq!(item(&due, "i")["due"], true);
    let tomorrow = private.snapshot(&mut planner, local("2026-11-03 00:01"));
    assert_eq!(tomorrow["selected"], "2026-11-03");
    assert_eq!(item(&tomorrow, "h")["done"], false);
    assert_eq!(planner.store["items"][1]["done_dates"][0], "2026-10-01");
    planner.selected = Some("2027-01-01".to_owned());
    let later = private.snapshot(&mut planner, local("2026-11-04 00:01"));
    assert_eq!(later["selected"], "2027-01-01");
}
