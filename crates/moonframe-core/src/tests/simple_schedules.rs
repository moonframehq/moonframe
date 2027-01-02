//! Simple's Schedules page: whose events a review lets a schedule read, and
//! what the page and a provider's message cost.
use {
    super::{plugin_packages::data, *},
    crate::{AppLayer, Roots, SHELL},
    serde_json::{Value, json},
};

const PAGE: &str = "schedules";
/// The page as the window shows it: the mod itself is never on screen.
const SHOWN: &str = "schedules#shown";

fn simple(user: &Path) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = root.join("examples/plugins/schedules");
    // As the app lays a plugin it ships, once the user turned it on.
    with_page(user, &page, |roots| roots.trusting(&page))
}

fn with_page(user: &Path, page: &Path, laid: impl FnOnce(Roots) -> Roots) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [root.join("examples/projects"), page.to_owned()];
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
    let mut ws = Workspace::open(laid(roots), false);
    // The page has no schedules on Windows, where these run too.
    ws.set_window(crate::WindowState {
        platform: crate::Platform::Macos,
        ..Default::default()
    });
    ws
}

/// What the chat provider tells the page, with `reviews` to decide.
fn schedules(reviews: Value) -> Data {
    data(json!({ "schedules": {
        "enabled": true, "connected": true, "zone": "UTC", "jobs": [], "inbox": [],
        "reviews": reviews,
    } }))
}

fn review(operation: &str, source: &str, package: Option<&str>) -> Value {
    json!({
        "review_id": "r", "operation": operation, "package": package,
        "expires_at": "2027-01-15T08:00:00Z", "next_times": [], "warnings": [],
        "plan": {
            "title": "Readings", "trigger": { "kind": "every", "seconds": 60 },
            "action": { "id": "source.latest", "version": 1, "input": { "source": source } },
            "delivery": { "kind": "notify", "when": "changed" },
        },
    })
}

#[test]
fn a_review_names_the_package_whose_events_it_lets_be_read() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let mut shown = |review: Value| {
        ws.send("provider:chat", PAGE, schedules(json!([review])));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        format!("{:?}", ws.slot(PAGE).unwrap().view().unwrap())
    };
    let ada = "packages/github.com/ada/weather";
    let events = "event:weather/reading";
    for operation in ["create", "edit", "resume", "run_now"] {
        let card = shown(review(operation, events, Some(ada)));
        assert!(card.contains(&format!("Installed at {ada}")), "{operation}");
    }
    assert!(shown(review("create", events, None)).contains("Not from an installed plugin"));
    // Nothing is let in by these.
    for card in [
        shown(review("delete", events, Some(ada))),
        shown(review("create", "simple-feeds", None)),
    ] {
        assert!(!card.contains("nstalled"));
    }
}

/// A job for one time is over in the service's eyes as its run begins.
#[test]
fn a_one_time_job_can_be_paused_while_its_run_is_not_over() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let part = jobs_part(&mut ws).unwrap();
    ws.send(
        &part,
        &part,
        data(json!({ "open": "weather/weather/once" })),
    );
    let mut shown = |state: &str, paused: bool| {
        let job = json!({
            "plugin": "weather", "mod": "weather", "name": "once", "state": "done",
            "paused": paused, "stopped": false, "trigger": { "kind": "at" },
            "runs": [{ "due": 1, "state": state, "attempt": 1 }],
        });
        let news = data(json!({ "plugin_jobs": { "jobs": [job] } }));
        ws.send("provider:jobs", &part, news);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let view = format!("{:?}", ws.slot(&part).unwrap().view().unwrap());
        let has = |label: &str| view.contains(&format!("\"{label}\""));
        (has("Pause"), has("Resume"))
    };
    for state in ["running", "waiting"] {
        assert_eq!(shown(state, false), (true, false), "{state}");
        assert_eq!(shown(state, true), (false, true), "{state}");
    }
    for state in ["done", "failed"] {
        assert_eq!(shown(state, false), (false, false), "{state}");
    }
}

/// Those who never open Schedules, or left it, are not drawn the jobs.
#[test]
fn only_the_page_on_screen_asks_for_the_jobs() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let asked = |ws: &mut Workspace| ws.take_outbox().iter().any(|(to, ..)| to == "jobs");
    assert!(!asked(&mut ws));
    ws.send("provider:chat", PAGE, schedules(json!([])));
    assert!(!asked(&mut ws));
    let part = jobs_part(&mut ws).unwrap();
    ws.send(SHELL, SHELL, data(json!({ "activity": false })));
    assert!(ws.slot(&part).is_none(), "{part} is still there");
}

/// The same page, installed by the user rather than shipped, is a plugin as
/// any other: it neither sees nor manages the jobs of the others.
#[test]
fn an_installed_page_of_that_name_does_not_manage_the_jobs() {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = root.join("examples/plugins/schedules");
    let mut ws = with_page(user.path(), &page, |roots| roots);
    assert_eq!(jobs_part(&mut ws), None);

    let jobs = crate::Grants {
        jobs: true,
        ..Default::default()
    };
    let mut ws = with_page(user.path(), &page, |roots| roots.granting(&page, jobs));
    ws.take_outbox();
    ws.send(SHELL, SHELL, data(json!({ "activity": PAGE })));
    let asked = plugin_packages::sent(&mut ws, "jobs");
    assert!(!asked.is_empty());
    for asked in asked {
        assert!(
            asked.get("app").is_none() && asked.get("by").is_some(),
            "{asked:?}"
        );
    }
}

#[test]
fn a_job_the_user_deleted_is_kept_apart_to_allow_again() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let part = jobs_part(&mut ws).unwrap();
    let gone = |name: &str| json!({ "plugin": "packages/weather", "mod": "weather", "name": name });
    let told = |ws: &mut Workspace, deleted: &[Value]| {
        let news = json!({ "plugin_jobs": { "jobs": [], "deleted": deleted.len() } });
        ws.send("provider:jobs", &part, data(news));
        if !deleted.is_empty() {
            let news = data(json!({ "deleted_jobs": deleted }));
            ws.send("provider:jobs", &part, news);
        }
    };
    // With no other job they are shown as well.
    told(&mut ws, &[gone("nag")]);
    let shown = |ws: &Workspace| format!("{:?}", ws.slot(&part).unwrap().view().unwrap());
    let first = shown(&ws);
    assert!(first.contains("Show 1 deleted job") && !first.contains("weather · nag"));
    ws.send(&part, &part, data(json!({ "deleted": true })));
    let all = shown(&ws);
    assert!(all.contains("weather · nag") && all.contains("Allow again"));
    ws.take_outbox();
    let named = gone("nag");
    ws.send(&part, &part, data(json!({ "allow": named })));
    let sent = plugin_packages::sent(&mut ws, "jobs");
    let asked = data(json!({ "app": true, "msg": { "allow": named } }));
    assert_eq!(sent, [asked]);

    // However many there are, each can be reached.
    let many: Vec<_> = (0..300).map(|n| gone(&format!("old-{n}."))).collect();
    told(&mut ws, &many);
    let some = shown(&ws);
    assert!(some.contains("Show all 300 deleted jobs") && !some.contains("old-299."));
    ws.send(&part, &part, data(json!({ "all_deleted": true })));
    assert!(shown(&ws).contains("old-299."));
    told(&mut ws, &[]);
    assert!(!shown(&ws).contains("deleted"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// 200 jobs, the most there can be, as the provider tells the page.
fn plugin_jobs(round: usize) -> Data {
    let jobs: Vec<_> = (0..200)
        .map(|n| {
            let run = json!({ "due": 1, "state": "done", "attempt": 1 });
            json!({
                "plugin": format!("packages/github.com/ada/p{}", n / 32), "mod": "weather",
                "name": format!("job-{n}"), "state": "active", "paused": false,
                "stopped": false, "next": 1_800_000_000 + round,
                "trigger": { "kind": "every", "seconds": 60 }, "runs": [run, run, run],
            })
        })
        .collect();
    data(json!({ "plugin_jobs": { "jobs": jobs } }))
}

/// Opens the page; its part that shows them asks as it is first drawn.
fn jobs_part(ws: &mut Workspace) -> Option<String> {
    ws.take_outbox();
    ws.send(SHELL, SHELL, data(json!({ "activity": PAGE })));
    assert!(ws.slot(SHOWN).is_some(), "the page is not open");
    let asked = ws.take_outbox().into_iter().find(|(to, ..)| to == "jobs");
    asked.map(|(_, part, _)| part)
}

#[test]
fn every_plugin_job_can_be_reached() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let part = jobs_part(&mut ws).unwrap();
    ws.send("provider:chat", SHOWN, schedules(json!([])));
    ws.send("provider:jobs", &part, plugin_jobs(0));
    let shown = |ws: &Workspace| format!("{:?}", ws.slot(&part).unwrap().view().unwrap());
    let first = shown(&ws);
    assert!(first.contains("p0 · job-0") && first.contains("Show all 200 jobs"));
    assert!(!first.contains("job-199"));
    ws.send(&part, &part, data(json!({ "all": true })));
    let all = shown(&ws);
    assert!(all.contains("p6 · job-199") && !all.contains("Show all"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Run on a build before a change and one after, back to back:
/// `cargo test --release -p moonframe-core schedules_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn schedules_cost() {
    const ROUNDS: usize = 2000;
    let time = |what: &str, act: &mut dyn FnMut(usize)| {
        let mut took: Vec<_> = (0..ROUNDS + 200)
            .map(|round| {
                let started = std::time::Instant::now();
                act(round);
                started.elapsed()
            })
            .skip(200)
            .collect();
        took.sort();
        println!(
            "{what}: p50 {:?}, p95 {:?}",
            took[ROUNDS / 2],
            took[ROUNDS * 95 / 100]
        );
    };
    let dir = tempfile::tempdir().unwrap();
    let source = "return mod {
        update = function(state, msg) return { n = msg } end,
        view = function(state) return ui.text(tostring(state and state.n)) end,
    }";
    write(dir.path(), "main.luau", source);
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    time("a provider's message to a small mod", &mut |round| {
        ws.send("provider:clock", SHELL, Data::Integer(round as i64));
    });

    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let page = |what: &str, ws: &mut Workspace| {
        time(what, &mut |round| {
            let card = review("create", &format!("event:weather/r{round}"), None);
            ws.send("provider:chat", PAGE, schedules(json!([card])));
        });
    };
    page("the page with a review", &mut ws);
    let Some(part) = jobs_part(&mut ws) else {
        println!("no plugin jobs in this build");
        return;
    };
    // Made ahead: only the app's part is timed.
    let mut told: Vec<_> = (0..ROUNDS + 200).map(plugin_jobs).collect();
    time("a change to 200 plugin jobs", &mut |round| {
        ws.send("provider:jobs", &part, told[round].clone());
    });
    ws.send(&part, &part, data(json!({ "all": true })));
    time("a change to 200 plugin jobs, all shown", &mut |round| {
        ws.send("provider:jobs", &part, std::mem::take(&mut told[round]));
    });
}
