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

/// The page's state, as a click left it.
fn state(ws: &Workspace) -> Data {
    ws.slot(PAGE).unwrap().state().unwrap().unwrap()
}

fn says(ws: &Workspace, texts: &[&str]) {
    let page = drawn(ws);
    for text in texts {
        assert!(page.contains(text), "{text} is not in:\n{page}");
    }
}

fn chats(ws: &mut Workspace) {
    let chats = "{ current = '1-1', titles = { ['1-1'] = 'Release notes', ['1-2'] = 'Inbox' } }";
    ws.send(
        PAGE,
        PAGE,
        data(&format!("{{ topic = 'simple/chats', value = {chats} }}")),
    );
}

#[test]
fn a_new_schedule_is_saved_as_the_form_says() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    tell(&mut ws, "'new'");
    says(&ws, &["New schedule", "Every day at 9:00 AM, reminds you."]);
    // Nothing to save yet.
    for words in [
        "{ set = 'title', value = 'Look around' }",
        "{ set = 'text', value = 'Sum up what is new.' }",
        "{ draft_kind = 'wake_conversation' }",
        "{ draft_days = 'weekdays' }",
        "{ draft_day = 'wed' }",
        "{ draft_time = { hour = 17, minute = 5 } }",
        "{ draft_lasts = '7d' }",
    ] {
        tell(&mut ws, words);
    }
    says(&ws, &[
        "Mondays, Tuesdays, Thursdays and Fridays at 5:05 PM, asks “Release notes”.",
        "7 days",
    ]);
    tell(&mut ws, "'save'");
    let sent = "{ scheduler = 'save', token = 1, kind = 'wake_conversation', title = 'Look around',
        text = 'Sum up what is new.', chat = '1-1', lasts = '7d',
        trigger = { kind = 'calendar', days = { 'mon', 'tue', 'thu', 'fri' }, time = '17:05', zone = 'UTC' } }";
    assert_eq!(asked(&mut ws), [data(sent)]);
    says(&ws, &["Saving…"]);
    tell(&mut ws, "'save'");
    assert!(asked(&mut ws).is_empty(), "a second click saves nothing");

    // An answer to something else leaves the form; its own closes it.
    tell(&mut ws, JOBS);
    says(&ws, &["What it does"]);
    let answer = |saved: &str| {
        let saved = format!("enabled = true, saved = {saved},");
        JOBS.replacen("enabled = true,", &saved, 1)
    };
    tell(&mut ws, &answer("{ token = 1, ok = true }"));
    assert!(!drawn(&ws).contains("What it does"));
    says(&ws, &["Take a break"]);
}

#[test]
fn a_schedule_every_few_hours_or_just_once() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "'new'");
    tell(&mut ws, "{ set = 'title', value = 'Call' }");
    tell(&mut ws, "{ set = 'text', value = 'Call.' }");
    let trigger = |ws: &mut Workspace| {
        tell(ws, "'save'");
        let sent = asked(ws).remove(0).get("trigger").cloned().unwrap();
        let token = state(ws).get("saving").cloned().unwrap();
        let mut failed = JOBS.replacen("enabled = true,", "enabled = true, error = 'Not now.', refused = true, saved = { ok = false, token = TOKEN },", 1);
        failed = failed.replace("TOKEN", &token.as_f64().unwrap().to_string());
        tell(ws, &failed);
        says(ws, &["Not now.", "What it does"]);
        sent
    };
    tell(&mut ws, "{ draft_runs = 'every' }");
    // Typing updates the interval live (without Enter) and validates bad text.
    tell(&mut ws, "{ set = 'every', value = '' }");
    says(&ws, &["Choose from every minute to every 30 days."]);
    tell(&mut ws, "{ set = 'every', value = 'abc' }");
    says(&ws, &["Enter a whole number."]);
    tell(&mut ws, "{ set = 'every', value = '3' }");
    says(&ws, &["Every 3 hours, reminds you."]);
    assert_eq!(
        trigger(&mut ws),
        data("{ kind = 'every', seconds = 10800 }")
    );
    // The + / - buttons nudge with numeric values and keep the input in sync.
    tell(&mut ws, "{ set = 'every', value = 4 }");
    says(&ws, &["Every 4 hours, reminds you."]);
    assert_eq!(
        state(&ws).get("draft").unwrap().get("every_text"),
        Some(&data("'4'"))
    );

    // It offers tomorrow. The month turns with the year.
    tell(&mut ws, "{ draft_runs = 'once' }");
    says(&ws, &[
        "Once, on Mon, Dec 28, 2026 at 9:00 AM, reminds you.",
    ]);
    tell(&mut ws, "{ draft_menu = 'date' }");
    tell(&mut ws, "{ draft_month = 2 }");
    says(&ws, &["February 2027"]);
    tell(&mut ws, "{ draft_date = '2027-02-28' }");
    says(&ws, &[
        "Once, on Sun, Feb 28, 2027 at 9:00 AM, reminds you.",
    ]);
    assert_eq!(
        trigger(&mut ws),
        data("{ kind = 'at', day = '2027-02-28', time = '09:00' }")
    );
    tell(&mut ws, "{ draft_date = '2026-12-26' }");
    says(&ws, &["That day is past."]);

    tell(&mut ws, "{ draft_runs = 'manual' }");
    assert_eq!(trigger(&mut ws), data("{ kind = 'manual' }"));
    // What went wrong goes with the form.
    tell(&mut ws, "'cancel'");
    assert_eq!(asked(&mut ws), [data("{ scheduler = 'dismiss' }")]);
}

#[test]
fn a_month_has_its_days_under_their_weekdays() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "'new'");
    tell(&mut ws, "{ draft_runs = 'once' }");
    // Leap days, a century's end, and months that begin or end a week.
    for (day, said) in [
        ("2027-02-01", "Mon, Feb 1, 2027"),
        ("2028-02-29", "Tue, Feb 29, 2028"),
        ("2028-03-01", "Wed, Mar 1, 2028"),
        ("2099-12-31", "Thu, Dec 31, 2099"),
        ("2100-03-01", "Mon, Mar 1, 2100"),
    ] {
        tell(&mut ws, &format!("{{ draft_date = '{day}' }}"));
        says(&ws, &[said]);
        tell(&mut ws, "{ draft_menu = 'date' }");
        says(&ws, &[&day[..4]]);
    }
}

#[test]
fn editing_starts_from_the_schedule_and_saves_that_one() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    tell(&mut ws, "{ open = 'b' }");
    says(&ws, &["Edit"]);
    asked(&mut ws);
    tell(&mut ws, "{ edit = 'b' }");
    // A paused one runs again once saved, and the button says so.
    says(&ws, &[
        "Edit schedule",
        "Every 10 minutes, reminds you.",
        "Look.",
        "Save and turn on",
    ]);
    tell(&mut ws, "{ set = 'text', value = 'Look again.' }");
    tell(&mut ws, "'save'");
    let sent = "{ scheduler = 'save', token = 1, job_id = 'b', revision = 4, kind = 'notify', title = 'Replies',
        text = 'Look again.', lasts = '30d', trigger = { kind = 'every', seconds = 600 } }";
    assert_eq!(asked(&mut ws), [data(sent)]);

    // It changed meanwhile: what was written stays, and is saved over that.
    let changed = JOBS.replacen("revision = 4", "revision = 5", 1).replacen(
        "enabled = true,",
        "enabled = true, error = 'It changed.', refused = true, saved = { ok = false, token = 1 },",
        1,
    );
    tell(&mut ws, &changed);
    says(&ws, &["It changed.", "Look again."]);
    tell(&mut ws, "'save'");
    let again = sent
        .replace("token = 1", "token = 2")
        .replace("revision = 4", "revision = 5");
    assert_eq!(asked(&mut ws), [data(&again)]);
}

#[test]
fn editing_keeps_what_an_agent_planned() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    // Its feeds check, approved: in another time zone, for an odd time.
    let plan = &JOBS[JOBS.find("plan = { title = \"NASA news\"").unwrap()..];
    let plan = plan[..plan.rfind("} },\n    } },").unwrap()]
        .replace("zone = \"UTC\"", "zone = \"Asia/Tokyo\"")
        .replace("\"30d\"", "\"12h\"");
    let job = format!(
        "jobs = {{ {{ job_id = 'n', revision = 2, title = 'NASA news', state = 'active', chat = '1-2', week = {{}}, {plan} }} }} }} }},"
    );
    tell(
        &mut ws,
        &JOBS.replacen("jobs = {", &format!("{job} _ = {{"), 1),
    );
    tell(&mut ws, "{ edit = 'n' }");
    says(&ws, &[
        "Every day at 9:00 AM, Asia/Tokyo time, checks your feeds and asks “Inbox” if something is new.",
        "In Asia/Tokyo time.",
        "Use my time zone",
        "12 hours",
        "Sum them up.",
    ]);
    tell(&mut ws, "'save'");
    let sent = "{ scheduler = 'save', token = 1, job_id = 'n', revision = 2, kind = 'wake_conversation', title = 'NASA news',
        text = 'Sum them up.', chat = '1-2', lasts = '12h',
        trigger = { kind = 'calendar', days = 'daily', time = '09:00', zone = 'Asia/Tokyo' } }";
    assert_eq!(asked(&mut ws), [data(sent)]);
}

#[test]
fn edits_while_saving_are_ignored() {
    let (_dir, mut ws) = open();
    tell(&mut ws, "'new'");
    tell(&mut ws, "{ set = 'title', value = 'Call' }");
    tell(&mut ws, "{ set = 'text', value = 'Call.' }");
    tell(&mut ws, "{ draft_runs = 'once' }");
    tell(&mut ws, "{ draft_menu = 'date' }");
    tell(&mut ws, "'save'");
    assert_eq!(asked(&mut ws).len(), 1);
    assert_eq!(state(&ws).get("draft").unwrap().get("menu"), None);

    // Typed text or clicks while saving cannot change the draft and then vanish.
    for msg in [
        "{ set = 'title', value = 'Changed late' }",
        "{ draft_runs = 'manual' }",
        "{ draft_menu = 'date' }",
    ] {
        tell(&mut ws, msg);
    }
    let draft = state(&ws).get("draft").unwrap().clone();
    assert_eq!(draft.get("title"), Some(&data("'Call'")));
    assert_eq!(draft.get("runs"), Some(&data("'once'")));
    assert_eq!(draft.get("menu"), None);

    // Once a save fails, editing resumes.
    let failed = JOBS.replacen(
        "enabled = true,",
        "enabled = true, error = 'Not now.', refused = true, saved = { ok = false, token = 1 },",
        1,
    );
    tell(&mut ws, &failed);
    tell(&mut ws, "{ set = 'title', value = 'Call again' }");
    assert_eq!(
        state(&ws).get("draft").unwrap().get("title"),
        Some(&data("'Call again'"))
    );
}

#[test]
fn editing_keeps_reminder_matching_title_for_short_instruction() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    let long = "a".repeat(513);
    let jobs = format!(
        r#"jobs = {{
            {{ job_id = 's', revision = 1, title = 'Standup', state = 'active', chat = '1-1', week = {{}},
               plan = {{ title = 'Standup', trigger = {{ kind = 'calendar', days = 'daily', time = '09:00', zone = 'UTC' }},
                         action = {{ id = 'reminder', input = {{ message = 'Standup' }} }},
                         delivery = {{ kind = 'wake_conversation', when = 'success', mode = 'repeat',
                                       instruction = 'Summarize PRs.', expires_in = '30d', limits = {{ turns = 1, wall_seconds = 180 }} }} }} }},
            {{ job_id = 'l', revision = 1, title = 'Long', state = 'active', chat = '1-1', week = {{}},
               plan = {{ title = 'Long', trigger = {{ kind = 'calendar', days = 'daily', time = '09:00', zone = 'UTC' }},
                         action = {{ id = 'reminder', input = {{ message = 'Long' }} }},
                         delivery = {{ kind = 'wake_conversation', when = 'success', mode = 'repeat',
                                       instruction = '{long}', expires_in = '30d', limits = {{ turns = 1, wall_seconds = 180 }} }} }} }},
        }},"#
    );
    tell(
        &mut ws,
        &JOBS.replacen("jobs = {", &format!("{jobs} _ = {{"), 1),
    );

    // Short instruction: message == title was explicit, so keep it on edit.
    tell(&mut ws, "{ edit = 's' }");
    says(&ws, &["Reminder sent with it", "Standup", "Summarize PRs."]);
    tell(&mut ws, "{ set = 'title', value = 'Morning standup' }");
    tell(&mut ws, "'save'");
    let sent = asked(&mut ws).remove(0);
    assert_eq!(sent.get("title"), Some(&data("'Morning standup'")));
    assert_eq!(sent.get("message"), Some(&data("'Standup'")));

    // Long instruction: message == title was generated by `fill`, so omit the extra box.
    tell(&mut ws, "'cancel'");
    tell(&mut ws, "{ edit = 'l' }");
    assert!(!drawn(&ws).contains("Reminder sent with it"));
    tell(&mut ws, "'save'");
    let sent = asked(&mut ws).remove(0);
    assert_eq!(sent.get("message"), None);
}

#[test]
fn editing_one_shot_recurring_wake_shows_it_stops_after_asking_once() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    let jobs = r#"jobs = {
        { job_id = 'o', revision = 1, title = 'Watch feeds', state = 'disarmed', chat = '1-2', week = {},
          plan = { title = 'Watch feeds', trigger = { kind = 'calendar', days = 'daily', time = '09:00', zone = 'UTC' },
                   action = { id = 'source.latest', input = { source = 'simple-feeds' } },
                   delivery = { kind = 'wake_conversation', when = 'changed', mode = 'once',
                                instruction = 'Alert me.', expires_in = '30d', limits = { turns = 1, wall_seconds = 180 } } } },
        { job_id = 'a', revision = 1, title = 'One time', state = 'disarmed', chat = '1-2', week = {},
          once = { day = '2026-12-28', time = '09:00' },
          plan = { title = 'One time', trigger = { kind = 'at', at = '2026-12-28T09:00:00Z' },
                   action = { id = 'reminder', input = { message = 'Ping.' } },
                   delivery = { kind = 'wake_conversation', when = 'success', mode = 'once',
                                instruction = 'Ping.', expires_in = '30d', limits = { turns = 1, wall_seconds = 180 } } } },
    },"#;
    tell(
        &mut ws,
        &JOBS.replacen("jobs = {", &format!("{jobs} _ = {{"), 1),
    );

    tell(&mut ws, "{ edit = 'o' }");
    says(&ws, &[
        "Every day at 9:00 AM, checks your feeds and asks “Inbox” if something is new. Stops after asking once.",
        "Save and turn on",
    ]);
    tell(&mut ws, "{ draft_runs = 'once' }");
    assert!(!drawn(&ws).contains("Stops after asking once."));
    tell(&mut ws, "{ draft_runs = 'days' }");
    says(&ws, &["Stops after asking once."]);
    tell(&mut ws, "{ draft_kind = 'notify' }");
    assert!(!drawn(&ws).contains("Stops after asking once."));

    // A one-time schedule switched to recurring repeats on save, so no one-ask note.
    tell(&mut ws, "'cancel'");
    tell(&mut ws, "{ edit = 'a' }");
    tell(&mut ws, "{ draft_runs = 'days' }");
    assert!(!drawn(&ws).contains("Stops after asking once."));
}

#[test]
fn schedules_in_the_rail_matches_whether_it_is_active_or_hidden() {
    const RAIL: &str = "shell/app-rail#rail";
    let (_dir, mut ws) = simple(true);
    let rail = |ws: &Workspace| format!("{:?}", ws.slot(RAIL).unwrap().view());
    let shell_bar = |ws: &Workspace| format!("{:?}", ws.shell().view().unwrap());

    // Off and idle: stays out of the rail until opened, when it shows as not kept.
    ws.set_host(
        "chat",
        data("{ scheduler = { enabled = false, count = 0, pending = 0, unread = false, attention = false }, bar = { kept = {}, hidden = {} } }"),
    );
    assert!(!rail(&ws).contains("app-schedules"));
    ws.send(SHELL, SHELL, data("{ activity = 'schedules' }"));
    assert!(rail(&ws).contains("app-schedules"));
    assert!(shell_bar(&ws).contains("Pin to the bar"));
    ws.send(RAIL, RAIL, data("{ menu = 'schedules' }"));
    assert!(rail(&ws).contains("Keep in Activity Bar"));

    // Active (even via a partial table without `pending`) puts it in the rail before opening.
    ws.send(SHELL, SHELL, data("{ activity = false }"));
    ws.set_host(
        "chat",
        data("{ scheduler = { unread = true }, bar = { kept = {}, hidden = {} } }"),
    );
    assert!(rail(&ws).contains("app-schedules"));

    // Hidden stays out until opened, then shows as temporary so it can be pinned back.
    ws.set_host(
        "chat",
        data("{ scheduler = { enabled = true, count = 1, pending = 0, unread = true, attention = false }, bar = { kept = {}, hidden = { 'schedules' } } }"),
    );
    assert!(!rail(&ws).contains("app-schedules"));
    ws.send(SHELL, SHELL, data("{ activity = 'schedules' }"));
    assert!(rail(&ws).contains("app-schedules"));
    assert!(shell_bar(&ws).contains("Pin to the bar"));
    ws.send(RAIL, RAIL, data("{ menu = 'schedules' }"));
    let menu = rail(&ws);
    assert!(menu.contains("Keep in Activity Bar"), "{menu}");
    ws.send(RAIL, RAIL, data("{ menu = '' }"));
    let chats_menu = rail(&ws);
    assert!(chats_menu.contains("Add Schedules Back"), "{chats_menu}");

    // Hidden and inactive still offers "Add Schedules Back" whether closed or open.
    ws.set_host(
        "chat",
        data("{ scheduler = { enabled = false, count = 0, pending = 0, unread = false, attention = false }, bar = { kept = {}, hidden = { 'schedules' } } }"),
    );
    ws.send(RAIL, RAIL, data("{ menu = '' }"));
    let chats_menu = rail(&ws);
    assert!(chats_menu.contains("Add Schedules Back"), "{chats_menu}");
    ws.send(SHELL, SHELL, data("{ activity = false }"));
    assert!(!rail(&ws).contains("app-schedules"));
    ws.send(RAIL, RAIL, data("{ menu = '' }"));
    let chats_menu = rail(&ws);
    assert!(chats_menu.contains("Add Schedules Back"), "{chats_menu}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn clicking_a_result_explains_what_it_did_and_links_to_its_schedule_or_chat() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    let at =
        "{ day = '2026-12-27', date = 'Dec 27', weekday = 'Sun', time = '12:52', half = 'PM' }";
    let inbox = format!(
        r#"inbox = {{
            {{ delivery_id = 'd1', job_id = 'a', title = 'Take a break', text = 'Stand up and stretch.', time = '2026-12-27T12:52:00Z', at = {at} }},
            {{ delivery_id = '', title = 'Replies', text = 'Check mentions.', time = '2026-12-27T11:00:00Z', at = {at} }},
            {{ delivery_id = 'd3', job_id = 'a', chat = '1-1', cwd = '/work/a', text = 'Posted update.', time = '2026-12-27T10:00:00Z', at = {at} }},
            {{ delivery_id = 'd4', job_id = 'gone', title = 'Old task', text = 'No longer scheduled.', time = '2026-12-27T09:00:00Z', at = {at} }},
            {{ delivery_id = 'd5', job_id = 'gone', chat = '1-1', cwd = '/work/a', text = 'Deleted chat job.', time = '2026-12-27T08:00:00Z', at = {at} }},
            {{ delivery_id = 'foo', title = 'Dup 1', text = 'A', time = '2026-12-27T07:00:00Z', at = {at} }},
            {{ delivery_id = 'foo', title = 'Dup 2', text = 'B', time = '2026-12-27T07:00:00Z', at = {at} }},
            {{ delivery_id = 'foo-2', title = 'Dup 3', text = 'C', time = '2026-12-27T07:00:00Z', at = {at} }},
        }},"#
    );
    tell(&mut ws, &JOBS.replacen("inbox = {},", &inbox, 1));
    assert!(!drawn(&ws).contains("What it did"));

    // Clicking a notify reminder explains it and lets you open + scroll to its schedule.
    tell(&mut ws, "{ result = 'd1' }");
    says(&ws, &[
        "Reminder here — does not wake a chat",
        "Show schedule",
        "Edit",
    ]);
    tell(&mut ws, "{ show_job = 'a' }");
    assert_eq!(asked(&mut ws), [data(
        "{ scheduler = 'select', job_id = 'a' }"
    )]);
    assert_eq!(state(&ws).get("open"), Some(&data("'a'")));
    assert_eq!(
        state(&ws).get("reveal"),
        Some(&data("{ key = 'schedule-a', seq = 1 }"))
    );
    tell(&mut ws, "{ show_job = 'a' }");
    assert_eq!(
        state(&ws).get("reveal"),
        Some(&data("{ key = 'schedule-a', seq = 2 }"))
    );
    // Switching views or opening a form clears stale reveal so returning won't re-scroll.
    tell(&mut ws, "'new'");
    assert_eq!(state(&ws).get("reveal"), None);
    tell(&mut ws, "'cancel'");
    tell(&mut ws, "{ show_job = 'a' }");
    tell(&mut ws, "{ open = 'a' }");
    assert_eq!(state(&ws).get("reveal"), None);

    // Empty delivery_id falls back to time+title and stays open when a newer item prepends.
    tell(&mut ws, "{ result = '2026-12-27T11_00_00Z-Replies' }");
    says(&ws, &[
        "Reminder here — does not wake a chat",
        "Show schedule",
    ]);
    let prepended = inbox.replacen(
        "inbox = {",
        &format!(
            "inbox = {{ {{ delivery_id = 'd0', job_id = 'a', title = 'Take a break', text = 'Newer run.', time = '2026-12-27T13:00:00Z', at = {at} }},"
        ),
        1,
    );
    tell(&mut ws, &JOBS.replacen("inbox = {},", &prepended, 1));
    says(&ws, &[
        "Check mentions.",
        "Reminder here — does not wake a chat",
    ]);
    tell(&mut ws, "{ show_job = 'b' }");
    assert_eq!(state(&ws).get("open"), Some(&data("'b'")));

    // A chat result shows which chat it posted in and offers Open chat.
    tell(&mut ws, "{ result = 'd3' }");
    says(&ws, &[
        "Posted in",
        "Release notes",
        "Open chat",
        "Show schedule",
    ]);

    // Deleted schedules (both notify and chat with job_id) say so without dead buttons.
    for id in ["d4", "d5"] {
        tell(&mut ws, &format!("{{ result = '{id}' }}"));
        let page = drawn(&ws);
        assert!(page.contains("This schedule was deleted."), "{id}:\n{page}");
        assert!(!page.contains("Show schedule"), "{id}:\n{page}");
    }

    // Unmatched or ambiguous legacy titles (no job_id) do NOT claim deletion.
    let dup_jobs = JOBS
        .replacen("title = \"Replies\"", "title = \"Take a break\"", 1)
        .replacen(
            "inbox = {},",
            &format!(
                "inbox = {{ {{ title = 'Take a break', text = 'Ambiguous.', time = '2026-12-27T11:00:00Z', at = {at} }}, {{ title = 'Renamed earlier', text = 'Renamed.', time = '2026-12-27T10:00:00Z', at = {at} }} }},"
            ),
            1,
        );
    tell(&mut ws, &dup_jobs);
    for (id, text) in [
        ("2026-12-27T11_00_00Z-Take_a_break", "Ambiguous."),
        ("2026-12-27T10_00_00Z-Renamed_earlier", "Renamed."),
    ] {
        tell(&mut ws, &format!("{{ result = '{id}' }}"));
        let page = drawn(&ws);
        assert!(page.contains(text), "{page}");
        assert!(!page.contains("This schedule was deleted."), "{page}");
        assert!(!page.contains("Show schedule"), "{page}");
    }
}

/// What a letter typed in the form costs with the month open. Run by hand, as the one below.
#[test]
#[ignore = "a timing, run by hand"]
fn schedules_form_cost() {
    let (_dir, mut ws) = open();
    chats(&mut ws);
    for click in [
        "'new'",
        "{ draft_kind = 'wake_conversation' }",
        "{ draft_runs = 'once' }",
        "{ draft_menu = 'date' }",
    ] {
        tell(&mut ws, click);
    }
    let mut took: Vec<_> = (0..350)
        .map(|round| {
            let typed = data(&format!("{{ set = 'text', value = 'Look {round}' }}"));
            let started = std::time::Instant::now();
            ws.send(PAGE, PAGE, typed);
            ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
            started.elapsed()
        })
        .skip(50)
        .collect();
    took.sort();
    println!("a letter: p50 {:?}, p95 {:?}", took[150], took[285]);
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
    let inbox_item = |n: usize, round: usize| {
        let at =
            "{ day = '2026-12-27', date = 'Dec 27', weekday = 'Sun', time = '12:52', half = 'PM' }";
        format!(
            "{{ delivery_id = 'd{n}', job_id = 'j{n}', title = 'Schedule {n}, {}', text = 'Stand up.', time = '2026-12-27T12:{n:02}:00Z', at = {at} }}",
            if n == 0 {
                round % 2
            } else {
                0
            }
        )
    };
    for count in [10, 100] {
        for (shows, with_inbox) in [("agenda", false), ("week", false), ("agenda", true)] {
            let (_dir, mut ws) = open();
            ws.send(PAGE, PAGE, data(&format!("{{ select = '{shows}' }}")));
            if with_inbox {
                ws.send(PAGE, PAGE, data("{ result = 'd0' }"));
            }
            let answers = [0, 1].map(|round| {
                let jobs: Vec<_> = (0..count).map(|n| job(n, round)).collect();
                let inbox = if with_inbox {
                    (0..20.min(count))
                        .map(|n| inbox_item(n, round))
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    String::new()
                };
                data(&format!(
                    "{{ schedules = {{ enabled = true, zone = 'UTC', holds = {{}}, inbox = {{ {inbox} }}, reviews = {{}}, days = {{ {{ id = '2026-12-27', label = 'Sunday', short = 'Sun', number = '27' }}, {{ id = '2026-12-28', label = 'Monday', short = 'Mon', number = '28' }} }}, jobs = {{ {} }} }} }}",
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
            let label = if with_inbox {
                "agenda+results"
            } else {
                shows
            };
            println!(
                "{count} schedules, {label}: p50 {:?}, p95 {:?}",
                took[ROUNDS / 2],
                took[ROUNDS * 95 / 100]
            );
        }
    }
}
