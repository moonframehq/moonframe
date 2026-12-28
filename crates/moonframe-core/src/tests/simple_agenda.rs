//! Simple's Schedules page (`apps/simple/mods/schedules`): what it shows of
//! the scheduler's jobs, and what a click on it asks of the chat provider.
use {
    super::{
        simple_plugins::{simple_with, sized},
        *,
    },
    crate::SHELL,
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
        review_id = "r", operation = "create", warnings = {}, identity = { chat = "1-1", agent = "claude", mode = "default", model = "" },
        next = { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "9:00", half = "AM" },
        week = { { day = "2026-12-28", date = "Dec 28", weekday = "Mon", time = "9:00", half = "AM" } },
        plan = { title = "NASA news", trigger = { kind = "calendar", days = "daily", time = "09:00", zone = "UTC" },
                 action = { id = "source.latest", input = { source = "simple-feeds" } },
                 delivery = { kind = "wake_conversation", when = "changed", mode = "repeat", instruction = "Sum them up.",
                              expires_in = "30d", limits = { turns = 1, wall_seconds = 300 } } },
    } },
} }"#;

fn open() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple_with(&[], &[]);
    sized(&mut ws, 1280, 800);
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
