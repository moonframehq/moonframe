//! Simple's Schedules page (`examples/plugins/schedules`): what it shows of
//! the scheduler's jobs, and what a click on it asks of the chat provider.
use {
    super::{simple_plugins::sized, *},
    crate::{AppLayer, MenuEntry, Roots, SHELL},
};

const PAGE: &str = "schedules#shown";

fn data(table: &str) -> Data {
    let lua = mlua::Lua::new();
    let value: mlua::Value = lua.load(format!("return {table}")).eval().unwrap();
    Data::read(&value).unwrap()
}

fn tell(ws: &mut Workspace, table: &str) {
    ws.send(PAGE, PAGE, data(table));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn drawn(ws: &Workspace) -> String {
    ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap().lines()
}

/// What the page asked of the scheduler since the last look, but for refreshes.
fn asked(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, ..)| to == "chat")
        .map(|(.., msg)| msg)
        .filter(|msg| {
            msg.get("scheduler")
                .is_some_and(|op| *op != "refresh".into())
        })
        .collect()
}

/// A reminder tomorrow, a paused one, and a new schedule that waits.
const JOBS: &str = r#"{ schedules = {
    enabled = true, zone = "UTC", holds = {}, inbox = {},
    days = {
        { id = "2026-12-27", label = "Sunday, December 27", short = "Sun", number = "27" },
        { id = "2026-12-28", label = "Monday, December 28", short = "Mon", number = "28" },
    },
    jobs = {
        { job_id = "a", revision = 1, title = "Take a break", state = "active", next_at = "2026-12-28T15:00:00Z",
          next = { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "3:00", half = "PM" },
          week = { { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "3:00", half = "PM" } },
          plan = { trigger = { kind = "calendar", days = { "mon", "tue", "wed", "thu", "fri" }, time = "15:00", zone = "UTC" },
                   action = { id = "reminder", input = { message = "Stand up." } }, delivery = { kind = "notify", when = "success" } } },
        { job_id = "b", revision = 4, title = "Replies", state = "paused", week = {},
          plan = { trigger = { kind = "every", seconds = 600 },
                   action = { id = "reminder", input = { message = "Look." } }, delivery = { kind = "notify", when = "success" } } },
    },
    reviews = { {
        review_id = "r", operation = "create", warnings = {}, next_times = {}, permissions = {}, expires_at = "2026-12-27T20:00:00Z", identity = { chat = "1-1", agent = "claude", mode = "default", model = "" },
        next = { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "9:00", half = "AM" },
        week = { { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "9:00", half = "AM" } },
        plan = { title = "NASA news", trigger = { kind = "calendar", days = "daily", time = "09:00", zone = "UTC" },
                 action = { id = "source.latest", input = { source = "simple-feeds" } },
                 delivery = { kind = "wake_conversation", when = "changed", mode = "repeat", instruction = "Sum them up.",
                              expires_in = "30d", limits = { turns = 1, wall_seconds = 300 } } },
    } },
} }"#;

fn simple(schedules: bool) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let plugin = root.join("examples/plugins/schedules");
    let mut packages = vec![root.join("examples/projects")];
    if schedules {
        packages.push(plugin.clone());
    }
    let roots = Roots::profile(
        root.join("app"),
        packages,
        Some(app),
        None,
        dir.path().join("user"),
    );
    let mut ws = Workspace::open(roots.trusting(&plugin), false);
    sized(&mut ws, 1280, 800);
    (dir, ws)
}

#[test]
fn only_the_plugin_offers_schedule_controls_even_with_pending_reviews() {
    for on in [false, true] {
        let (_dir, mut ws) = simple(on);
        ws.set_host(
            "chat",
            data("{ scheduler = { enabled = true, pending = 1 } }"),
        );
        let offered = ws.menus().iter().flat_map(|m| &m.items).any(|entry| {
            matches!(entry, MenuEntry::Item(item) if item.label == "Schedules" && item.available && entry.listed())
        });
        assert_eq!(offered, on);
        let bar = format!("{:?}", ws.shell().view().unwrap());
        assert_eq!(bar.contains("Review schedules"), on);
        ws.send(SHELL, SHELL, data("{ activity = 'schedules' }"));
        assert_eq!(ws.slot(PAGE).is_some(), on);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}

fn open() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(true);
    ws.send(SHELL, SHELL, data("{ activity = 'schedules' }"));
    tell(&mut ws, JOBS);
    ws.take_outbox();
    (dir, ws)
}

#[test]
fn the_agenda_says_what_runs_and_what_waits() {
    let (_dir, ws) = open();
    let page = drawn(&ws);
    for text in [
        "1 active, 1 waiting for you",
        "Every day at 9:00 AM, check your feeds. If something is new, wake the chat",
        "Sum them up.",
        "30 days from your approval",
        "Tomorrow",
        "Weekdays at 3:00 PM",
        "Every 10 minutes",
    ] {
        assert!(page.contains(text), "{text} is not in:\n{page}");
    }
    assert!(!page.contains("UTC"), "{page}");
}

#[test]
fn a_click_acts_at_once_and_delete_asks_first() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ open = 'a' }");
    let select = asked(&mut ws);
    assert_eq!(select, [data("{ scheduler = 'select', job_id = 'a' }")]);
    let page = drawn(&ws);
    assert!(page.contains("Run now") && page.contains("Pause"), "{page}");

    tell(&mut ws, "{ ask_delete = 'a' }");
    assert!(asked(&mut ws).is_empty(), "it asks first");
    assert!(drawn(&ws).contains("Delete this schedule?"));
    let delete = "{ scheduler = 'delete', job_id = 'a', revision = 1 }";
    tell(&mut ws, delete);
    assert_eq!(asked(&mut ws), [data(delete)]);
}

#[test]
fn the_week_shows_what_waits_too() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ select = 'week' }");
    let page = drawn(&ws);
    let nasa = page
        .find("NASA news, 9:00 AM, waits for your approval")
        .unwrap();
    assert!(
        nasa < page.find("Take a break, 3:00 PM").unwrap(),
        "by the clock:\n{page}"
    );
    assert!(page.contains("Today") && page.contains("Mon"), "{page}");
    assert!(!page.contains("Every 10 minutes"), "paused:\n{page}");
}

#[test]
fn a_schedule_keeps_its_color_as_others_go() {
    let (_dir, mut ws) = open();
    let color = |ws: &Workspace, id: &str| {
        let state = ws.slot(PAGE).unwrap().state().unwrap().unwrap();
        state.get("inks").unwrap().get(id).cloned()
    };
    let (a, b) = (color(&ws, "a"), color(&ws, "b"));
    assert!(b.is_some() && a != b && color(&ws, "r") != b);
    // The first of them is gone.
    let rest = JOBS.replacen("{ job_id = \"a\"", "{ job_id = \"c\"", 1);
    tell(&mut ws, &rest);
    assert_eq!(color(&ws, "a"), None);
    assert_eq!(color(&ws, "b"), b);
}

#[test]
fn a_scheduler_that_is_down_is_not_asked_again_and_again() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ open = 'a' }");
    assert_eq!(asked(&mut ws).len(), 1);
    // Each answer lacks the history, as it does while nothing can be read.
    for _ in 0..3 {
        tell(&mut ws, JOBS);
    }
    assert!(asked(&mut ws).is_empty());
}

#[test]
fn history_says_an_agent_ran_only_where_one_did() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ open = 'a' }");
    let told = |ws: &mut Workspace, delivery: &str| {
        let kind = JOBS.replacen("{ kind = \"notify\", when = \"success\" }", delivery, 1);
        let due =
            "{ day = '2026-12-27', date = 'Dec 27', weekday = 'Sun', time = '3:00', half = 'PM' }";
        let runs = format!(
            "enabled = true, detail = {{ job = {{ job_id = 'a' }} }}, runs = {{ {{ run = {{ state = 'unchanged', due = {due} }}, deliveries = {{ {{ state = 'completed' }} }} }} }},"
        );
        tell(ws, &kind.replacen("enabled = true,", &runs, 1));
        drawn(ws)
    };
    let page = told(&mut ws, "{ kind = 'notify', when = 'success' }");
    assert!(page.contains("Told you"), "{page}");
    let page = told(&mut ws, "{ kind = 'chat', target = 'b', when = 'success' }");
    assert!(
        page.contains("Posted in") && !page.contains("Woke"),
        "{page}"
    );
    let page = told(
        &mut ws,
        "{ kind = 'wake_conversation', target = 'b', when = 'success', instruction = 'Look.', expires_in = '30d', limits = { turns = 1, wall_seconds = 300 } }",
    );
    assert!(page.contains("Woke"), "{page}");
}

#[test]
fn history_shows_what_a_failed_check_sent() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ open = 'a' }");
    let mut told = |state: &str, sent: &str| {
        let jobs = JOBS.replacen("when = \"success\"", "when = \"failure\"", 1);
        let runs = format!(
            "enabled = true, detail = {{ job = {{ job_id = 'a' }} }}, runs = {{ {{ run = {{ state = '{state}' }}, deliveries = {{ {sent} }} }} }},"
        );
        tell(&mut ws, &jobs.replacen("enabled = true,", &runs, 1));
        drawn(&ws)
    };
    let page = told("failed", "{ state = 'completed' }");
    assert!(
        page.contains("Told you") && page.contains("The check failed"),
        "{page}"
    );
    let page = told("failed", "{ state = 'failed', reason = 'Chat is gone' }");
    assert!(
        page.contains("Did not work") && page.contains("Chat is gone"),
        "{page}"
    );
    assert!(told("failed", "").contains("Could not check"));
    assert!(told("unchanged", "").contains("no trouble"));
}

#[test]
fn only_a_new_or_edited_schedule_says_its_time_starts_anew() {
    let (_dir, mut ws) = open();
    let resume = JOBS
        .replacen("operation = \"create\"", "operation = \"resume\", job_id = \"b\"", 1)
        .replacen(
            "job_id = \"b\",",
            "job_id = \"b\", ends = { day = \"2026-12-28\", date = \"Dec 28\", weekday = \"Mon\", time = \"6:15\", half = \"PM\" },",
            1,
        );
    tell(&mut ws, &resume);
    let page = drawn(&ws);
    assert!(!page.contains("from your approval"), "{page}");
    assert!(page.contains("Tomorrow at 6:15 PM"), "{page}");
}

#[test]
fn a_schedule_with_no_runs_left_is_not_one_run_by_hand() {
    let (_dir, mut ws) = open();
    let next = "next = { day = \"2026-12-28\", date = \"Dec 28\", weekday = \"Mon\", time = \"3:00\", half = \"PM\" },\n          week";
    let ending = JOBS.replacen(next, "week", 1);
    assert_ne!(ending, JOBS);
    tell(&mut ws, &ending);
    let page = drawn(&ws);
    assert!(
        page.contains("Ending") && !page.contains("When you run it"),
        "{page}"
    );
    let manual = ending.replacen("kind = \"calendar\"", "kind = \"manual\"", 1);
    tell(&mut ws, &manual);
    let page = drawn(&ws);
    assert!(
        page.contains("When you run it") && !page.contains("Ending"),
        "{page}"
    );
}

#[test]
fn a_schedule_shows_whatever_its_state() {
    let (_dir, mut ws) = open();
    for (state, group) in [
        ("attention", "Needs attention"),
        ("disarmed", "Finished"),
        ("expired", "Finished"),
        ("paused", "Paused"),
    ] {
        let state = format!("state = \"{state}\"");
        tell(&mut ws, &JOBS.replacen("state = \"active\"", &state, 1));
        let page = drawn(&ws);
        assert!(
            page.contains(group) && page.contains("Take a break"),
            "{page}"
        );
    }
}

#[test]
fn a_refused_click_can_be_dismissed_and_a_spent_schedule_not_resumed() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "{ open = 'b' }");
    assert!(drawn(&ws).contains("Resume"));
    let refused = JOBS
        .replacen(
            "enabled = true,",
            "enabled = true, error = 'It changed.', refused = true,",
            1,
        )
        .replacen(
            "state = \"paused\",",
            "state = \"paused\", spent = true,",
            1,
        );
    tell(&mut ws, &refused);
    let page = drawn(&ws);
    assert!(
        page.contains("It changed.") && page.contains("Dismiss"),
        "{page}"
    );
    assert!(!page.contains("Resume"), "{page}");
}

/// What an answer from the scheduler costs the page, with many schedules. Run
/// by hand: `cargo test --release -p moonframe-core schedules_page_cost --
/// --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn schedules_page_cost() {
    const ROUNDS: usize = 300;
    let job = |n: usize, round: usize| {
        let at =
            "{ day = '2026-12-28', date = 'Dec 28', weekday = 'Mon', time = '3:00', half = 'PM' }";
        format!(
            "{{ job_id = 'j{n}', revision = 1, title = 'Schedule {n}, {}', state = 'active', next_at = '2026-12-28T15:00:00Z', next = {at}, week = {{ {at} }},
               plan = {{ trigger = {{ kind = 'calendar', days = 'daily', time = '15:00', zone = 'UTC' }},
                         action = {{ id = 'reminder', input = {{ message = 'Stand up.' }} }}, delivery = {{ kind = 'notify', when = 'success' }} }} }}",
            if n == 0 { round % 2 } else { 0 }
        )
    };
    for count in [10, 100] {
        for shows in ["agenda", "week"] {
            let (_dir, mut ws) = open();
            ws.send(PAGE, PAGE, data(&format!("{{ select = '{shows}' }}")));
            let answers = [0, 1].map(|round| {
                let jobs: Vec<_> = (0..count).map(|n| job(n, round)).collect();
                data(&format!(
                    "{{ schedules = {{ enabled = true, zone = 'UTC', holds = {{}}, inbox = {{}}, reviews = {{}}, days = {{ {{ id = '2026-12-27', label = 'Sunday', short = 'Sun', number = '27' }}, {{ id = '2026-12-28', label = 'Monday', short = 'Mon', number = '28' }} }}, jobs = {{ {} }} }} }}",
                    jobs.join(",")
                ))
            });
            let mut took = Vec::new();
            for round in 0..ROUNDS + 50 {
                let answer = answers[round % 2].clone();
                let started = std::time::Instant::now();
                ws.send(PAGE, PAGE, answer);
                ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
                if round >= 50 {
                    took.push(started.elapsed());
                }
            }
            took.sort();
            println!(
                "{count} schedules, {shows}: p50 {:?}, p95 {:?}",
                took[ROUNDS / 2],
                took[ROUNDS * 95 / 100]
            );
        }
    }
}
