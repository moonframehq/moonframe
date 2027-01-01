//! What a user waits for in Simple's own window, with a long conversation
//! shown and 50 kept: each change timed from its start to the end of the first
//! frame drawn after it, with the part Luau and the workspace took (`change`).
//! Markdown is parsed off the main thread, so new text may show a frame or
//! more later: that wait is not in these times. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::simple_frame_bench -- --ignored --nocapture
//!
//! `MOONFRAME_SIMPLE_REPO=DIR` loads another checkout's `app`, `examples` and
//! `apps`, so two versions of the Luau can be timed with one build.

use {
    super::*,
    moonframe_core::{Data, Roots, SHELL, WindowState},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

const CHATS: usize = 50;
/// Turns of a conversation the provider shares whole: a prompt, a run of
/// tools and an answer.
const TURNS: usize = 40;
/// Chats shared whole, the most it does; of the others, only the last turns.
const WHOLE: usize = 4;
const SHORT_TURNS: usize = 2;
const WARMUP: usize = 30;
const FRAMES: usize = 200;
/// A 120 Hz frame.
const BUDGET: Duration = Duration::from_micros(8_333);

const ANSWER: &str = "Here is **what I found** in `src/lib.rs`, with [a link](https://example.com).\n\n\
    | Entry | Type | What it is |\n| --- | --- | --- |\n| `main.rs` | source | The entry point |\n| `build/` | folder | What was built |\n\n\
    ```rust\nfn main() {\n    let total: u32 = (1..=10).sum();\n    println!(\"{total}\");\n}\n```\n\n\
    - First, the parser reads it.\n- Then the *writer* saves it.\n\nNothing else changed.";

fn tools(turn: usize) -> Data {
    let items = ["Read src/lib.rs", "cargo test"].map(|title| {
        Data::map([
            ("type", "tool".into()),
            ("id", format!("{turn}-{title}").into()),
            ("kind", "execute".into()),
            ("title", title.into()),
            ("status", "done".into()),
            ("detail", "ok".into()),
            ("files", Data::List(Vec::new())),
            ("steps", 0.into()),
        ])
    });
    Data::map([
        ("type", "tools".into()),
        ("key", format!("t{turn}").into()),
        ("title", "Read 1 file, ran 1 command".into()),
        ("status", "done".into()),
        ("count", 2.into()),
        ("failed", 0.into()),
        ("more", 0.into()),
        ("files", Data::List(Vec::new())),
        ("items", Data::List(items.to_vec())),
    ])
}

/// A conversation whose last answer has grown by `words`.
fn rows(number: usize, words: usize) -> Data {
    let row = |kind: &str, key: String, text: String| {
        Data::map([
            ("type", kind.into()),
            ("key", key.into()),
            ("text", text.into()),
        ])
    };
    let first = if number <= WHOLE {
        0
    } else {
        TURNS - SHORT_TURNS
    };
    let turns = (first..TURNS).flat_map(|turn| {
        let grown = if turn + 1 == TURNS {
            format!("{ANSWER}\n\n{}", "word ".repeat(words))
        } else {
            ANSWER.to_owned()
        };
        [
            row(
                "user",
                format!("u{turn}"),
                format!("Chat {number}: and number {turn}?"),
            ),
            tools(turn),
            row("answer", format!("a{turn}"), grown),
        ]
    });
    Data::List(turns.collect())
}

/// `app.chat`: the answer of chat `growing` is `words` longer.
fn service(growing: usize, words: usize) -> Data {
    let chat = |number: usize| {
        let words = if number == growing {
            words
        } else {
            0
        };
        let view = Data::map([
            (
                "status",
                if number == growing {
                    "working"
                } else {
                    "idle"
                }
                .into(),
            ),
            ("title", format!("Chat {number}").into()),
            ("accepts", true.into()),
            ("rows", rows(number, words)),
            ("permissions", Data::List(Vec::new())),
        ]);
        Data::map([
            ("id", format!("c{number}").into()),
            ("owner", SHELL.into()),
            ("cwd", format!("/mods/window-{number}").into()),
            ("agent", "claude".into()),
            ("status", "live".into()),
            ("view", view),
        ])
    };
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List((1..=CHATS).map(chat).collect())),
    ])
}

/// Shows a chat, as a click in the list of chats does.
fn show(number: usize) -> Data {
    let open = Data::map([
        ("chat", format!("c{number}").into()),
        ("window", Data::Integer(number as i64)),
        ("title", format!("Chat {number}").into()),
    ]);
    Data::map([("open", open)])
}

fn open_real(cx: &mut TestAppContext) -> Window<'_> {
    let repo = std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    let user = tempfile::tempdir().unwrap();
    let mut layers = ["app", "examples/projects", "apps/simple"]
        .map(|folder| repo.join(folder))
        .to_vec();
    layers.push(user.path().to_owned());
    let mut workspace = Workspace::open(Roots::new(layers), false);
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    workspace.set_host("chat", service(1, 0));
    let mut window = open_with_root(
        cx,
        workspace,
        user,
        crate::launch::built_in_views(),
        Natives::default(),
        Root::new,
    );
    window
        .cx
        .simulate_resize(gpui_kit::size(px(1180.), px(760.)));
    window.settle();
    window
}

/// Times `change` and the frame after it, `FRAMES` times.
fn time(
    window: &mut Window<'_>,
    what: &str,
    change: impl FnMut(&mut VisualTestContext, &Entity<MoonframeApp>, usize),
) {
    time_from(window, what, |_, _| {}, change);
}

/// [`time`], each from what `ready` leaves, once that is drawn.
fn time_from(
    window: &mut Window<'_>,
    what: &str,
    mut ready: impl FnMut(&mut VisualTestContext, &Entity<MoonframeApp>),
    mut change: impl FnMut(&mut VisualTestContext, &Entity<MoonframeApp>, usize),
) {
    let app = window.app.clone();
    let mut samples = Vec::with_capacity(FRAMES);
    for step in 0..WARMUP + FRAMES {
        ready(window.cx, &app);
        window.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        window.cx.run_until_parked();
        let start = Instant::now();
        change(window.cx, &app, step);
        let changed = start.elapsed();
        let shown = window.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        });
        if step >= WARMUP {
            samples.push((shown, changed));
        }
        window.cx.run_until_parked();
    }
    samples.sort();
    let at = |q: usize| samples[(samples.len() * q / 100).min(samples.len() - 1)].0;
    let mut changes: Vec<_> = samples.iter().map(|sample| sample.1).collect();
    changes.sort();
    let late = samples.iter().filter(|sample| sample.0 > BUDGET).count();
    println!(
        "{what:<34} p50 {:>9.2?}  p95 {:>9.2?}  max {:>9.2?}  change p50 {:>9.2?}  over 8.33 ms: {late}/{FRAMES}",
        at(50),
        at(95),
        at(100),
        changes[changes.len() / 2],
    );
}

/// Neither notifies the app: the frame [`time`] draws is the one that shows
/// it. A test window would draw another at once, and one more as each
/// document is parsed, where the app draws once a refresh.
fn publish(cx: &mut VisualTestContext, app: &Entity<MoonframeApp>, data: Data) {
    with(cx, app, |workspace| {
        workspace.set_host("chat", data);
    });
}

fn send(cx: &mut VisualTestContext, app: &Entity<MoonframeApp>, msg: Data) {
    with(cx, app, |workspace| workspace.send(SHELL, SHELL, msg));
}

fn with(
    cx: &mut VisualTestContext,
    app: &Entity<MoonframeApp>,
    change: impl FnOnce(&mut Workspace),
) {
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            change(&mut app.workspace);
            // No provider or window answers here.
            app.workspace.take_outbox();
            app.workspace.take_requests();
        });
    });
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_simple(cx: &mut TestAppContext) {
    let mut window = open_real(cx);
    let app = window.app.clone();
    send(window.cx, &app, show(1));
    window.settle();
    window.cx.update(|_, cx| {
        let problems = app.read(cx).workspace.problems();
        // The library alone lacks the native ones: the bench tells their data.
        let real = problems
            .iter()
            .find(|(_, error)| !error.to_string().contains("this build has no native"));
        assert!(real.is_none(), "{problems:?}");
    });
    let shown = |window: &mut Window<'_>, text: &str| {
        let app = window.app.clone();
        window.cx.read_entity(&app, |app, _| {
            // A view of the conversation serves one chat after another.
            (0..5).any(|seat| {
                let key = format!("shell/agent-chat#talk-{seat}");
                let view = app.workspace.slot(&key).and_then(|slot| slot.view());
                format!("{view:?}").contains(text)
            })
        })
    };
    assert!(shown(&mut window, "Chat 1: and number 39?"));

    time(&mut window, "nothing changed", |_, _, _| {});

    // The shown chat's agent asks something, in the chat, and no more changes.
    let answer = window.cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            crate::question::Question::new("bot", "Delete it?", "For good.", &["Delete", "Cancel"])
                .ask_in_chat("window-1", app, window, cx)
        })
    });
    window.settle();
    let over = window.cx.update(|window, _| window.has_active_prompt());
    assert!(!over, "it is not in the chat");
    time(&mut window, "a question waiting in the chat", |_, _, _| {});
    // Told no by its last answer, for what follows to be timed without it.
    window
        .cx
        .update(|window, cx| crate::question::in_chat::refuse(window, cx));
    window.settle();
    drop(answer);

    // Made ahead: what the provider's thread does is not the window's.
    let mut answers: Vec<Data> = (0..WARMUP + FRAMES)
        .map(|step| service(1, step + 1))
        .collect();
    answers.reverse();
    time(&mut window, "a word of the answer shown", |cx, app, _| {
        publish(cx, app, answers.pop().unwrap());
    });
    let mut answers: Vec<Data> = (0..WARMUP + FRAMES)
        .map(|step| service(30, step + 1))
        .collect();
    answers.reverse();
    time(&mut window, "a word in a chat not shown", |cx, app, _| {
        publish(cx, app, answers.pop().unwrap());
    });

    let middle = point(px(590.), px(300.));
    time(&mut window, "the conversation scrolled", |cx, _, step| {
        let down = if (step / 50) % 2 == 0 {
            60.
        } else {
            -60.
        };
        cx.simulate_event(ScrollEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(down))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
    });

    // Release builds name no elements: look for the message box from below.
    let focused = (0..12).any(|up| {
        window.click_at(point(px(590.), px(740. - 10. * up as f32)));
        window.typed("zz");
        shown(&mut window, "zz")
    });
    assert!(focused, "the message box has no focus");
    time(&mut window, "a letter typed", |cx, _, _| {
        cx.simulate_input("q")
    });
    assert!(shown(&mut window, "qqqq"), "nothing was typed");

    time(&mut window, "another chat shown", |cx, app, step| {
        send(cx, app, show(step % WHOLE + 1));
    });
    // One at a time: the other is put back before the clock starts.
    for (what, from, to) in [
        ("Home shown", show(1), Data::from("home")),
        ("a chat shown from Home", "home".into(), show(1)),
    ] {
        time_from(
            &mut window,
            what,
            |cx, app| send(cx, app, from.clone()),
            |cx, app, _| send(cx, app, to.clone()),
        );
    }
}
