//! Times what the plugins of `examples/plugins` do again and again, each with
//! its app loaded and full of data: a timer's minute, a provider's
//! publication, a key typed. Each is the whole message or publication, the
//! mod's `update` and every view that ran after it:
//!
//!   cargo bench --locked -p moonframe-core --bench plugins_bench
//!
//! A provider's publication is timed without the plugin first, which is what
//! it costs an app before the plugin is installed.

use {
    moonframe_core::{AppLayer, Data, HostPermission, HostPermissions, Needs, Roots, Workspace},
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 1_000;
const WARMUP: usize = 50;
/// The project the starter app shows.
const ROOT: &str = "/code/one";

fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => Data::Bool(*value),
        Value::Number(value) => value.as_i64().map_or_else(
            || Data::Number(value.as_f64().unwrap_or(0.0)),
            Data::Integer,
        ),
        Value::String(value) => Data::from(value.as_str()),
        Value::Array(values) => Data::List(values.iter().map(data).collect()),
        Value::Object(fields) => Data::map(
            fields
                .iter()
                .map(|(key, value)| (key.as_str(), data(value))),
        ),
    }
}

/// The starter app or Simple, with a plugin or none.
fn open(simple: bool, plugin: Option<&str>) -> BenchResult<Workspace> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut packages: Vec<PathBuf> = plugin
        .map(|plugin| repo.join("examples/plugins").join(plugin))
        .into_iter()
        .collect();
    let layer = simple.then(|| {
        packages.insert(0, repo.join("examples/projects"));
        AppLayer {
            path: repo.join("apps/simple"),
            keep: Vec::new(),
        }
    });
    let nobody = std::env::temp_dir().join("moonframe-plugins-bench-no-user");
    let roots = Roots::profile(repo.join("app"), packages, layer, None, nobody);
    let mut workspace = Workspace::open(roots, false);
    workspace.set_host(
        "clock",
        data(&json!({ "today": "2026-12-23", "day": 20810 })),
    );
    workspace.set_host("docs", data(&json!({ "available": true, "root": ROOT })));
    workspace.take_outbox();
    Ok(workspace)
}

fn time(
    label: &str,
    workspace: &mut Workspace,
    mut act: impl FnMut(&mut Workspace, usize),
) -> BenchResult {
    for i in 0..WARMUP {
        act(workspace, i);
    }
    workspace.take_outbox();
    let mut samples = Vec::with_capacity(ITERATIONS);
    for i in WARMUP..WARMUP + ITERATIONS {
        let started = Instant::now();
        act(workspace, i);
        samples.push(started.elapsed());
        workspace.take_outbox();
    }
    if !workspace.problems().is_empty() {
        return Err(format!("{label}: {:?}", workspace.problems()).into());
    }
    say(label, samples);
    Ok(())
}

fn say(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let at = |q: usize| -> Duration { samples[(samples.len() * q / 100).min(samples.len() - 1)] };
    println!(
        "{label}: p50={:.1?}  p95={:.1?}  p99={:.1?}",
        at(50),
        at(95),
        at(99)
    );
}

/// Messages of `from` to the plugin itself.
fn messages(
    label: &str,
    simple: bool,
    (plugin, from): (&str, &str),
    before: &[(&str, Value)],
    message: impl Fn(usize) -> Value,
) -> BenchResult {
    let mut workspace = open(simple, Some(plugin))?;
    for (from, message) in before {
        workspace.send(from, plugin, data(message));
    }
    time(label, &mut workspace, |workspace, i| {
        workspace.send(from, plugin, data(&message(i)));
    })
}

/// A provider's publications, without the plugin and with it.
fn publications(
    label: &str,
    simple: bool,
    plugin: &str,
    key: &str,
    before: &[(&str, Value)],
    value: impl Fn(usize) -> Value,
) -> BenchResult {
    let mut drawn = Vec::new();
    for with in [None, Some(plugin)] {
        let mut workspace = open(simple, with)?;
        for (from, message) in before.iter().filter(|_| with.is_some()) {
            workspace.send(from, plugin, data(message));
        }
        let label = format!(
            "{label}, {}",
            if with.is_some() {
                "with it"
            } else {
                "without"
            }
        );
        let mut views = 0;
        time(&label, &mut workspace, |workspace, i| {
            views += workspace.set_host(key, data(&value(i)));
        })?;
        drawn.push(views);
    }
    if drawn[1] <= drawn[0] {
        return Err(format!("{label}: the plugin did not draw again").into());
    }
    Ok(())
}

/// Draw It, shown in Simple's activity bar: a press on an empty pad, then
/// each point the pointer goes through over 20 boxes drawn before.
fn strokes() -> BenchResult {
    const PAD: &str = "draw-it#shown";
    let show = || json!({ "activity": "draw-it" });
    let ink = |phase: &str, x: f64, y: f64| {
        data(
            &json!({ "ink": true, "phase": phase, "x": x, "y": y, "width": 640.0, "height": 560.0 }),
        )
    };
    let mut workspace = open(true, Some("draw-it"))?;
    workspace.send("shell", "shell", data(&show()));
    if workspace.slot(PAD).is_none() {
        return Err("Draw It is not shown".into());
    }
    time(
        "Draw It, a press on an empty pad",
        &mut workspace,
        |workspace, _| {
            workspace.send(PAD, PAD, ink("down", 0.5, 0.5));
        },
    )?;
    workspace.send(PAD, PAD, ink("up", 0.5, 0.5));
    for n in 0..20 {
        let (x, y) = (
            0.02 + f64::from(n % 5) * 0.19,
            0.02 + f64::from(n / 5) * 0.24,
        );
        workspace.send(PAD, PAD, ink("down", x, y));
        for (right, down) in [(0.15, 0.0), (0.15, 0.2), (0.0, 0.2)] {
            workspace.send(PAD, PAD, ink("move", x + right, y + down));
        }
        workspace.send(PAD, PAD, ink("up", x, y));
    }
    time(
        "Draw It, a point of a stroke among 20 shapes",
        &mut workspace,
        |workspace, i| {
            // A stroke of 100 points, then the next.
            if i % 100 == 0 {
                workspace.send(PAD, PAD, ink("down", 0.1, 0.1));
            }
            let at = 0.1 + f64::from(u32::try_from(i % 100).unwrap_or(0)) * 0.008;
            workspace.send(PAD, PAD, ink("move", at, at));
        },
    )
}

/// Worktrees: a chat's line of news among 200 worktrees with 50 chats, and
/// the repositories read again. Both redraw its whole sidebar.
fn worktrees() -> BenchResult {
    const PLUGIN: &str = "worktrees";
    let path = |n: usize| format!("/trees/{}/{n}", n / 10);
    let projects = |i: usize| {
        let list: Vec<Value> = (0..200)
            .map(|n| {
                let first = n / 10 * 10;
                let trees: Vec<Value> = (first..first + 10)
                    .map(|n| json!({ "path": path(n), "branch": format!("branch-{n}"), "primary": n == first }))
                    .collect();
                json!({ "path": path(n), "name": format!("{n}"), "branch": format!("branch-{n}"), "added": i % 90,
                    "deleted": 3, "time": 60, "subject": "Last commit", "worktrees": trees })
            })
            .collect();
        json!({ "available": true, "now": 3_660, "projects": list })
    };
    let chats = |i: usize| {
        let list: Vec<Value> = (0..50)
            .map(|n| {
                json!({ "id": format!("c{n}"), "owner": "shell", "status": "live", "cwd": path(n * 4),
                    "view": { "title": format!("Chat {n}"), "status": "working", "newest": format!("{}", i * usize::from(n == 0)) } })
            })
            .collect();
        json!({ "available": true, "chats": list })
    };
    for (label, key, other) in [
        ("one of 50 chats going on", "chat", "projects"),
        ("200 worktrees read again", "projects", "chat"),
    ] {
        let value = |key: &str, i: usize| {
            if key == "chat" {
                chats(i)
            } else {
                projects(i)
            }
        };
        for with in [None, Some(PLUGIN)] {
            let mut workspace = open(true, with)?;
            workspace.set_host(other, data(&value(other, 0)));
            // Simple draws a sidebar only while it is open.
            workspace.send("shell", "shell", data(&json!({ "sidebar": true })));
            let side = if with.is_some() {
                "with it"
            } else {
                "without"
            };
            time(
                &format!("Worktrees, {label}, {side}"),
                &mut workspace,
                |workspace, i| {
                    workspace.set_host(key, data(&value(key, i)));
                },
            )?;
        }
    }
    Ok(())
}

/// Report Issue, on in Simple from the start: one of 50 chats going on
/// without it, with its panel closed and open, then a key typed in the panel.
fn report_issue() -> BenchResult {
    const REPORT: &str = "report-issue";
    let topic = json!({ "topic": "simple/chats", "value": { "current": "c1" } });
    let chats = |i: usize| {
        let chats: Vec<Value> = (0..50)
            .map(|n| {
                json!({ "id": format!("c{n}"), "agent": "claude", "status": "live",
                    "view": { "title": format!("Chat {n}"), "status": "working", "newest": format!("{}", i * usize::from(n == 0)) } })
            })
            .collect();
        data(&json!({ "available": true, "chats": chats }))
    };
    let shown = |open_panel: bool| -> BenchResult<Workspace> {
        let mut workspace = open(true, Some(REPORT))?;
        workspace.set_host("chat", chats(0));
        workspace.set_host(
            "crash",
            data(&json!({ "message": "it broke ".repeat(200) })),
        );
        workspace.send("topic", REPORT, data(&topic));
        if open_panel {
            workspace.send(REPORT, REPORT, Data::from("toggle"));
        }
        Ok(workspace)
    };
    // Taking turns, so what else the machine does slows all three alike.
    let mut cases = [
        ("without", open(true, None)?, Vec::new(), 0),
        ("with it closed", shown(false)?, Vec::new(), 0),
        ("with it open", shown(true)?, Vec::new(), 0),
    ];
    for i in 0..WARMUP + ITERATIONS {
        for (_, workspace, samples, views) in &mut cases {
            let value = chats(i);
            let started = Instant::now();
            let drawn = workspace.set_host("chat", value);
            let took = started.elapsed();
            workspace.take_outbox();
            if i >= WARMUP {
                samples.push(took);
                *views += drawn;
            }
        }
    }
    let views = [cases[0].3, cases[1].3, cases[2].3];
    if views[1] != views[0] || views[2] <= views[0] {
        return Err(format!("Report Issue: views run without, closed and open: {views:?}").into());
    }
    for (label, workspace, samples, _) in cases {
        if !workspace.problems().is_empty() {
            return Err(format!("{label}: {:?}", workspace.problems()).into());
        }
        say(
            &format!("Report Issue, one of 50 chats going on, {label}"),
            samples,
        );
    }
    let mut workspace = shown(true)?;
    let text = "Something went wrong. ".repeat(200);
    time(
        "Report Issue, a key in 4 KB of words",
        &mut workspace,
        |workspace, i| {
            workspace.send(
                REPORT,
                REPORT,
                data(&json!({ "msg": "type", "value": format!("{text}{i}") })),
            );
        },
    )
}

/// One of 50 chats going on in Simple with Worktrees, as it is and in an app
/// that guards that provider from it, then a message the app asks about.
fn guarded() -> BenchResult {
    fn needs(_: &Data) -> Needs {
        Needs::Permission("bench.send")
    }
    let named = |name| HostPermission {
        name,
        title: name,
        icon: "eye",
        what: name,
    };
    let permissions = HostPermissions::new(["bench.read", "bench.send"].map(named))
        .reading("bench", "bench.read")
        .sending("bench", needs);
    let permissions = Arc::new(permissions);
    let value = |i: usize| {
        let rows: Vec<Value> = (0..50)
            .map(|n| json!({ "id": n, "newest": i * usize::from(n == 0) }))
            .collect();
        data(&json!({ "rows": rows }))
    };
    for is_guarded in [false, true] {
        let mut workspace = open(true, Some("worktrees"))?;
        if is_guarded {
            let roots = workspace.roots().clone().guarding(permissions.clone());
            workspace.set_roots(roots);
        }
        let side = if is_guarded {
            "guarded"
        } else {
            "not guarded"
        };
        time(
            &format!("A provider nobody reads, {side}"),
            &mut workspace,
            |workspace, i| {
                workspace.set_host("bench", value(i));
            },
        )?;
        time(
            &format!("A message of the shell's to it, {side}"),
            &mut workspace,
            |workspace, i| {
                let from = "shell";
                workspace.send(
                    from,
                    "provider:bench",
                    Data::Integer(i64::try_from(i).unwrap_or(0)),
                );
            },
        )?;
    }
    Ok(())
}

fn main() -> BenchResult {
    for open in [false, true] {
        let toggle = [("tailscale", json!("toggle"))];
        publications(
            if open {
                "Tailscale, menu open"
            } else {
                "Tailscale, icon only"
            },
            true,
            "tailscale",
            "tailscale",
            if open {
                &toggle
            } else {
                &[]
            },
            |i| {
                if i % 2 == 0 {
                    json!({"state": "Running", "ip": "100.64.0.1"})
                } else {
                    json!({"state": "Stopped"})
                }
            },
        )?;
    }
    worktrees()?;
    strokes()?;
    report_issue()?;
    guarded()?;

    let chat = json!({ "topic": "simple/chats", "value": { "current": "c1" } });

    messages(
        "Focus Timer, a second of the last minute",
        true,
        ("focus-timer", "provider:clock"),
        &[
            ("focus-timer", json!("start")),
            ("focus-timer", json!("toggle")),
        ],
        |i| json!({ "clock": "focus", "left": 60 - i % 60, "ends": 1_800_000_000 }),
    )?;

    publications(
        "Caffeine, one of 50 chats going on",
        true,
        "caffeine",
        "chat",
        &[],
        |i| {
            let chats: Vec<Value> = (0..50)
                .map(|n| {
                    json!({ "id": format!("c{n}"), "owner": "shell", "status": "live",
                        "view": { "title": format!("Chat {n}"), "status": "working", "newest": format!("{}", i * usize::from(n == 0)) } })
                })
                .collect();
            json!({ "available": true, "chats": chats })
        },
    )?;

    publications(
        "Chat List, a new entry in one of 50 chats",
        true,
        "chat-list",
        "chat",
        &[],
        |i| {
            let chats: Vec<Value> = (0..50)
                .map(|n| {
                    json!({ "id": format!("c{n}"), "owner": "shell", "status": "live", "cwd": format!("/mods/window-{n}"),
                        "view": { "title": format!("Chat {n}"), "status": "working", "newest": format!("{}", i * usize::from(n == 0)) } })
                })
                .collect();
            json!({ "available": true, "chats": chats, "interface": { "navigation": "chat-list" } })
        },
    )?;

    let mut dates: Vec<(&str, Value)> = Vec::new();
    for i in 0..50 {
        dates.push((
            "countdown",
            json!({ "titled": true, "value": format!("Trip {i}") }),
        ));
        dates.push((
            "countdown",
            json!({ "select": (20_800 + i * 3).to_string() }),
        ));
        dates.push(("countdown", json!("add")));
    }
    dates.push(("countdown", json!("toggle")));
    publications(
        "Countdown, a new day, 50 dates open",
        true,
        "countdown",
        "clock",
        &dates,
        |i| json!({ "today": "2026-12-23", "day": 20_810 + i }),
    )?;

    let mut items = vec![("topic", chat.clone())];
    items.extend((0..100).map(|i| {
        (
            "checklist",
            json!({ "add": true, "value": format!("To do {i}") }),
        )
    }));
    messages(
        "Checklist, a tick among 100",
        true,
        ("checklist", "checklist"),
        &items,
        |i| json!({ "toggle": i % 100 + 1 }),
    )?;

    let note = "Something to remember. ".repeat(900);
    messages(
        "Notes, a key in a note of 20 KB",
        true,
        ("notes", "notes"),
        &[("topic", chat)],
        |i| json!({ "write": "chat:c1", "value": format!("{note}{i}") }),
    )?;

    publications(
        "Review Queue, 50 pull requests",
        false,
        "review-queue",
        "github",
        &[],
        |i| {
            let pulls: Vec<Value> = (0..50)
            .map(|n| {
                json!({
                    "number": n, "title": format!("Change {n}"), "url": "https://github.com/a/b/pull/1",
                    "author": { "login": if n % 2 == 0 { "me" } else { "sam" } }, "reviewers": ["me"],
                    "checks": { "total": 9, "passed": i % 9, "failed": 0, "pending": 9 - i % 9 },
                })
            })
            .collect();
            json!({ "available": true, "auth": { "status": "signed_in" }, "viewer": { "login": "me" }, "prs": pulls })
        },
    )?;

    let recipes: String = (0..60)
        .map(|n| format!("# What it does\ntask-{n}:\n    true\n"))
        .collect();
    let tasks = [
        (
            "provider:docs",
            json!({ "reply": ROOT, "action": "read", "ok": true, "path": "justfile", "text": recipes }),
        ),
        ("tasks", json!({ "open": "just task-1" })),
    ];
    publications(
        "Tasks, output of one among 60",
        false,
        "tasks",
        "shell",
        &tasks,
        |i| {
            json!({ "available": true, "runs": [{
            "id": "1", "owner": "tasks", "command": "just task-1", "cwd": ROOT,
            "status": "running", "text": format!("line {i}\n").repeat(200),
        }] })
        },
    )?;

    publications("Weather, 6 places", true, "weather", "weather", &[], |i| {
        let days: Vec<Value> = (0..7)
            .map(|n| json!({ "date": format!("2026-12-{}", 20 + n), "code": 2, "high": i % 30, "low": 3, "rain": 20 }))
            .collect();
        let places: Vec<Value> = (0..6)
            .map(|n| {
                json!({ "id": n, "name": format!("Place {n}"), "region": "Somewhere", "days": days,
                    "now": { "code": 1, "celsius": i % 30, "day": true } })
            })
            .collect();
        json!({ "places": places, "searching": false })
    })
}
