//! What a frame of `ui.agent_map` costs with all its sessions in view, while
//! it pans, zooms, plays and is scrubbed. Run in release:
//!
//!   cargo test --release -p moonframe --features capture,agent-map agent_map::bench -- --ignored --nocapture

use {
    gpui_kit::{AppContext as _, HeadlessAppContext, px, size},
    moonframe_agent_map::{Agent, Board, find::Find, view::AgentMapView},
    std::{
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// `count` sessions of eight runs each in ten projects, every eighth having
/// started the next seven, twenty of them at work, and ten messages a session.
fn board(count: usize) -> Board {
    let end = 7 * 86_400;
    let agents: Vec<Agent> = (0..count)
        .map(|n| {
            let start = (n as i64 * 7919) % (end - 9000);
            let mut runs: Vec<(i64, i64)> = (0..8)
                .map(|run| start + run * 1100)
                .map(|start| (start, start + 60 + (n as i64 * 31) % 900))
                .collect();
            if n % (count / 20) == 0 {
                runs.push((end - 300, -1));
            }
            Agent {
                id: n.to_string(),
                title: format!("Session {n}"),
                project: format!("Project {}", n / 8 % 10),
                app: "Claude Code".to_owned(),
                runs,
                ..Agent::default()
            }
        })
        .collect();
    let mut board = Board {
        end,
        parents: (0..count)
            .map(|n| (n % 8 != 0).then(|| n - n % 8))
            .collect(),
        children: vec![Vec::new(); count],
        links: (0..count * 10)
            .map(|n| moonframe_agent_map::board::Link {
                from: n * 13 % count,
                to: n * 29 % count,
                at: end * n as i64 / (count * 10) as i64,
            })
            .collect(),
        agents,
        ..Board::default()
    };
    for child in 0..count {
        if let Some(parent) = board.parents[child] {
            board.children[parent].push(child);
        }
    }
    board
}

/// How long this thread has run. Unlike the clock on the wall it leaves out
/// waiting for a core, so a busy machine changes it little.
fn worked() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

fn told(mut runs: Vec<Duration>) -> String {
    runs.sort();
    let ms = |at: usize| runs[at].as_secs_f64() * 1000.0;
    format!(
        "{:>5.2} / {:>5.2}",
        ms(runs.len() / 2),
        ms(runs.len() * 95 / 100)
    )
}

#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    println!("ms a frame, median / 95th of 100, against 8.33");
    for count in [850, 5000] {
        let mut view = None;
        let handle = cx
            .open_window(size(px(1100.0), px(850.0)), |_, cx| {
                let made = cx.new(AgentMapView::new);
                view = Some(made.clone());
                made
            })
            .expect("a headless window");
        let view = view.expect("the view");
        let draw = |cx: &mut HeadlessAppContext| {
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("drawn");
        };
        draw(&mut cx);
        cx.update(|cx| {
            view.update(cx, |view, cx| {
                view.set_days(7, cx);
                view.set_board(Arc::new(board(count)), cx);
            })
        });
        cx.run_until_parked();
        for _ in 0..5 {
            draw(&mut cx);
        }
        let mut time =
            |step: &dyn Fn(&mut AgentMapView, usize, &mut gpui_kit::Context<AgentMapView>)| {
                let runs: Vec<(Duration, Duration)> = (0..100)
                    .map(|n| {
                        let (start, before) = (Instant::now(), worked());
                        // Ending an update draws a window that something in it
                        // made dirty: that is the frame.
                        cx.update(|cx| view.update(cx, |view, cx| step(view, n, cx)));
                        (start.elapsed(), worked() - before)
                    })
                    .collect();
                let (wall, busy) = runs.into_iter().unzip();
                format!("{} (cpu {})", told(wall), told(busy))
            };
        let idle = time(&|_, _, cx| cx.notify());
        let zoom = time(&|view, n, cx| {
            view.zoom_by(
                if n % 2 == 0 {
                    1.05
                } else {
                    1.0 / 1.05
                },
                cx,
            )
        });
        let scrub = time(&|view, n, cx| view.seek_to(n as f32 / 100.0, cx));
        let play = time(&|view, n, cx| {
            if n == 0 {
                view.seek_to(0.6, cx);
                view.set_speed(10.0);
                view.play(true, cx);
            }
            cx.notify();
        });
        let search = time(&|view, n, cx| {
            if n == 0 {
                view.live(cx);
            }
            view.set_find(Find::new(&format!("session {}", n % 10), []), cx);
        });
        println!(
            "{count:>6} still     {idle}\n       zooming   {zoom}\n       scrubbing {scrub}\n       playing   {play}\n       searching {search}"
        );
    }
}

/// `count` messages of a day between the user, forty chats and three
/// sub-agents of each, in every group.
fn talk(count: usize) -> moonframe_agent_map::Talk {
    let agent = |id: String, parent: Option<String>| {
        serde_json::json!({
            "id": id, "app": "claude", "name": format!("Look into {id}"), "parent": parent,
            "folder": "/work", "since": null,
        })
    };
    let agents: Vec<_> = (0..40)
        .flat_map(|chat| {
            let own = move |n| agent(format!("{chat}/{n}"), Some(chat.to_string()));
            std::iter::once(agent(chat.to_string(), None)).chain((0..3).map(own))
        })
        .collect();
    let day = 86_400_000;
    let messages: Vec<_> = (0..count)
        .map(|n| {
            let chat = serde_json::json!({ "agent": (n * 7 % 40).to_string() });
            let helper = serde_json::json!({ "agent": format!("{}/{}", n * 7 % 40, n % 3) });
            let (from, to, kind) = match n % 6 {
                0 => ("user".into(), chat, serde_json::json!("prompt")),
                1 => (chat, helper, serde_json::json!("task")),
                2 => (helper, chat, serde_json::json!("answer")),
                3 => (chat.clone(), chat, serde_json::json!("woken")),
                4 => (chat, serde_json::json!({ "shared": "memory" }), serde_json::json!({ "shared": "read" })),
                _ => (chat, "user".into(), serde_json::json!("reply")),
            };
            serde_json::json!({
                "id": n.to_string(), "at": day * n / count, "from": from, "to": to, "kind": kind,
                "words": { "said": { "text": format!("Message {n}: {}", "what was found there ".repeat(8)), "cut": true } },
            })
        })
        .collect();
    let written =
        serde_json::json!({ "from": 0, "at": day, "agents": agents, "messages": messages });
    moonframe_agent_map::Talk::read(&written.to_string()).expect("a day")
}

/// What a frame of the list costs, with a sequence beside it:
///
///   cargo test --release -p moonframe --features capture,agent-map agent_map::bench::talk_frames -- --ignored --nocapture
#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn talk_frames() {
    use moonframe_agent_map::view::TalkView;
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    println!("ms a frame, median / 95th of 100, against 8.33");
    for count in [600, 5000] {
        let mut view = None;
        cx.open_window(size(px(1100.0), px(850.0)), |_, cx| {
            let made = cx.new(TalkView::new);
            view = Some(made.clone());
            made
        })
        .expect("a headless window");
        let view = view.expect("the view");
        let talk = talk(count);
        cx.update(|cx| view.update(cx, |view, cx| view.set_talk(Arc::new(talk), cx)));
        cx.run_until_parked();
        let mut time = |step: &dyn Fn(&mut TalkView, usize, &mut gpui_kit::Context<TalkView>)| {
            let runs: Vec<(Duration, Duration)> = (0..100)
                .map(|n| {
                    let (start, before) = (Instant::now(), worked());
                    cx.update(|cx| view.update(cx, |view, cx| step(view, n, cx)));
                    (start.elapsed(), worked() - before)
                })
                .collect();
            let (wall, busy) = runs.into_iter().unzip();
            format!("{} (cpu {})", told(wall), told(busy))
        };
        let still = time(&|_, _, cx| cx.notify());
        let scrub = time(&|view, n, cx| view.seek(864_000 * n as i64, cx));
        println!("{count:>6} still     {still}\n       scrubbing {scrub}");
    }
}

/// `count` events of ten publishers on two streams each, all followed by six.
fn flow(count: usize) -> moonframe_agent_map::Flow {
    let streams: Vec<_> = (0..20)
        .map(|n| serde_json::json!({ "name": format!("mod-{}/said-{n}", n / 2), "by": format!("mod-{}", n / 2) }))
        .collect();
    let follows: Vec<_> = (0..120)
        .map(|n| serde_json::json!({ "stream": n / 6, "name": format!("follower-{}", n % 6), "start": 0, "seen": count }))
        .collect();
    let events: Vec<_> = (0..count)
        .map(|n| (n * 7 % 20, n / 20 + 1, 86_400 * n / count))
        .collect();
    let written = serde_json::json!({ "from": 0, "at": 86_400, "streams": streams, "follows": follows, "events": events });
    moonframe_agent_map::Flow::read(&written.to_string()).expect("events")
}

/// The most a flow draws, and more: a thousand streams of as many publishers,
/// with as many followers.
fn crowded(count: usize) -> moonframe_agent_map::Flow {
    let many = 1000;
    let streams: Vec<_> = (0..many)
        .map(|n| serde_json::json!({ "name": format!("mod-{n}/said"), "by": format!("mod-{n}") }))
        .collect();
    let follows: Vec<_> = (0..many)
        .map(|n| serde_json::json!({ "stream": n % 50, "name": format!("follower-{n}"), "start": 0, "seen": count }))
        .collect();
    let events: Vec<_> = (0..count)
        .map(|n| (n * 7 % 60, n / 60 + 1, 86_400 * n / count))
        .collect();
    let written = serde_json::json!({ "from": 0, "at": 86_400, "streams": streams, "follows": follows, "events": events });
    moonframe_agent_map::Flow::read(&written.to_string()).expect("events")
}

/// What a frame of the flow costs, still, scrubbed, and played with the lights
/// of what passes:
///
///   cargo test --release -p moonframe --features capture,agent-map agent_map::bench::flow_frames -- --ignored --nocapture
#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn flow_frames() {
    use moonframe_agent_map::view::TalkView;
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    println!("ms a frame, median / 95th of 100, against 8.33");
    let flows: [(&str, usize, fn(usize) -> moonframe_agent_map::Flow); 3] = [
        ("", 600, flow),
        ("", 10_000, flow),
        (" crowded", 10_000, crowded),
    ];
    for (kind, count, made) in flows {
        let mut view = None;
        cx.open_window(size(px(1100.0), px(850.0)), |_, cx| {
            let made = cx.new(TalkView::new);
            view = Some(made.clone());
            made
        })
        .expect("a headless window");
        let view = view.expect("the view");
        let read = Instant::now();
        let flow = Arc::new(made(count));
        let read = read.elapsed();
        cx.update(|cx| view.update(cx, |view, cx| view.set_flow(flow, cx)));
        cx.run_until_parked();
        let mut time = |step: &dyn Fn(&mut TalkView, usize, &mut gpui_kit::Context<TalkView>)| {
            let runs: Vec<(Duration, Duration)> = (0..100)
                .map(|n| {
                    let (start, before) = (Instant::now(), worked());
                    cx.update(|cx| view.update(cx, |view, cx| step(view, n, cx)));
                    (start.elapsed(), worked() - before)
                })
                .collect();
            let (wall, busy) = runs.into_iter().unzip();
            format!("{} (cpu {})", told(wall), told(busy))
        };
        let still = time(&|_, _, cx| cx.notify());
        let scrub = time(&|view, n, cx| view.seek(864_000 * n as i64, cx));
        let play = time(&|view, n, cx| {
            if n == 0 {
                view.seek(1, cx);
                view.play(true, cx);
            }
            cx.notify();
        });
        println!(
            "{count:>6}{kind} read      {read:.1?} (off the UI thread)\n       still     {still}\n       scrubbing {scrub}\n       playing   {play}"
        );
    }
}
