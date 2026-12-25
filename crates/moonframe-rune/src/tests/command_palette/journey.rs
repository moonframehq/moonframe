//! Two independent inspector clicks on the live reason, one Rune window.
//! The host owns approval. Only the test knows which glyph to point at.
#[cfg(unix)]
#[path = "interactive.rs"]
mod interactive;
#[path = "live.rs"]
mod live;
#[path = "mounted.rs"]
mod mounted;
#[path = "worker.rs"]
mod worker;
use crate::tests::command_palette::driver;

use {
    crate::{
        Moonframe, Ui, on_key, poll,
        tests::{
            FRAME,
            command_palette::{
                press,
                review::{cursor, disabled, receipts},
            },
            settle,
        },
        view, watch,
    },
    driver::Host,
    moonframe_core::SHELL,
    rune::{Env, Key, KeyEvent, Mods, Pick, Runtime},
    std::{
        path::Path,
        sync::{Arc, mpsc},
    },
};

#[derive(Clone, Copy)]
struct Expected {
    text: &'static str,
    query: &'static str,
    index: i64,
    flipped: bool,
}

const INITIAL: Expected = Expected {
    text: "Save first",
    query: "run",
    index: 2,
    flipped: false,
};
const APPLIED: Expected = Expected {
    text: "Unavailable: Save first",
    ..INITIAL
};
const FLIPPED: Expected = Expected {
    text: "Unavailable: Needs sync",
    flipped: true,
    ..APPLIED
};
const EDITED: Expected = Expected {
    query: "ru",
    index: 1,
    ..FLIPPED
};
const UNDONE: Expected = Expected {
    text: "Needs sync",
    ..EDITED
};

fn check(window: &Runtime<Ui>, expected: Expected) {
    cursor(window, expected.query, "b", expected.index);
    disabled(&window.state.workspace(), expected.flipped);
    assert!(
        window
            .elements()
            .iter()
            .any(|el| el.role == "textbox" && el.focused && !el.exiting)
    );
}

struct Sample {
    point: (f32, f32),
    glyphs: usize,
}

// Pick the entire composed line at 1x, including centers outside its still
// animating width. Restricting the scan to the text box would hide misses.
fn observe(window: &Runtime<Ui>, stage: &str, expected: Expected, first: bool) -> Sample {
    check(window, expected);
    let elements = window.elements();
    let b = elements
        .iter()
        .find(|el| el.text.as_deref() == Some("Run B") && !el.exiting)
        .unwrap();
    assert!(b.parent.is_some());
    let details: Vec<_> = elements
        .iter()
        .filter(|el| {
            el.opacity > 0.
                && el.visible[2] > 0.
                && el.visible[3] > 0.
                && el
                    .text
                    .as_deref()
                    .is_some_and(|s| s.contains("Save first") || s.contains("Needs sync"))
        })
        .collect();
    let [detail] = details.as_slice() else {
        panic!(
            "{stage}: expected exactly one reason, found {}",
            details.len()
        );
    };
    assert_eq!(detail.text.as_deref(), Some(expected.text));
    assert_eq!(detail.parent, b.parent);
    assert!(!detail.exiting);
    let [x, y, width, height] = detail.visible;
    let points = glyph_centers(window, detail.visible);
    let mut exact = 0;
    let mut ancestor = 0;
    let mut other = 0;
    let mut empty = 0;
    for &(cx, cy) in &points {
        match window.element_at_with(cx, cy, Pick::new().transparent(true)) {
            Some(hit) if hit.path() == detail.path => exact += 1,
            Some(hit)
                if detail
                    .path
                    .strip_prefix(hit.path())
                    .is_some_and(|s| s.starts_with('/')) =>
            {
                ancestor += 1
            },
            Some(_) => other += 1,
            None => empty += 1,
        }
    }
    let &(px, py) = points.get(points.len() / 2).expect("visible reason glyph");
    let middle_hit = window
        .element_at_with(px, py, Pick::new().transparent(true))
        .is_some_and(|hit| hit.path() == detail.path);
    let frame = if first {
        "first"
    } else {
        "settled"
    };
    eprintln!(
        "journey_rune,{stage},{frame},{},{},{},b,true,0,{},{x:.2},{y:.2},{width:.2},{height:.2},{px:.2},{py:.2},{},{exact},{ancestor},{other},{empty},{middle_hit}",
        window.stats.commits,
        expected.query,
        expected.index,
        expected.text,
        points.len()
    );
    assert!(exact > 0, "no exact reason text hit at {stage} {frame}");
    if !first {
        assert_eq!(exact, points.len(), "{stage}: settled text missed a glyph");
    }
    Sample {
        point: (px, py),
        glyphs: points.len(),
    }
}

fn glyph_centers(window: &Runtime<Ui>, [x, y, _, height]: [f32; 4]) -> Vec<(f32, f32)> {
    let mut points = Vec::new();
    for glyph in &window.instances {
        if !rune::compose::is_glyph(glyph) || glyph.fill[3] <= 0. {
            continue;
        }
        let [gx, gy, w, h] = glyph.rect;
        let (cx, cy) = (gx + w / 2., gy + h / 2.);
        let [l, t, r, bottom] = glyph.clip;
        // Run B ends with the reason. No tag or shortcut follows it.
        if cx < x
            || !(y..y + height).contains(&cy)
            || !(l..r).contains(&cx)
            || !(t..bottom).contains(&cy)
        {
            continue;
        }
        points.push((cx, cy));
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

fn propose(
    window: &mut Runtime<Ui>,
    host: &mut Host,
    undo: bool,
) -> impl FnMut(&mut Runtime<Ui>, serde_json::Value) -> serde_json::Value + use<> {
    let expected = if undo {
        EDITED
    } else {
        INITIAL
    };
    let (agent, client) = host.arm();
    Moonframe::new("palette")
        .window_agent(agent)
        .configure_capture(&mut window.state);
    let (post, wakes) = mpsc::channel();
    window.state.install_agent(move |drain| {
        let _ = post.send(drain);
    });
    let sample = observe(
        window,
        if undo {
            "repick"
        } else {
            "pick"
        },
        expected,
        false,
    );
    window.update(|ui, _| ui.inspect_for(SHELL));
    settle(window);
    assert!(window.state.inspecting.asker.is_some());
    let (x, y) = sample.point;
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(window);
    assert!(window.state.inspecting.asker.is_none());
    check(window, expected);
    let commits = window.stats.commits;
    let views = window.state.workspace().views_run();
    let ask = move |window: &mut Runtime<Ui>, request| {
        let reply = client.submit(request).unwrap();
        assert!(!window.update_if(wakes.try_recv().unwrap()));
        reply.try_recv().unwrap()
    };
    host.propose(undo, |request| ask(window, request));
    assert_eq!(window.stats.commits, commits);
    assert_eq!(window.state.workspace().views_run(), views);
    check(window, expected);
    ask
}

impl driver::ReviewWindow for Runtime<Ui> {
    fn read_review<R>(&mut self, read: impl FnOnce(&moonframe_core::Workspace) -> R) -> R {
        read(&self.state.workspace())
    }
}

fn first_frame(
    window: &mut Runtime<Ui>,
    root: &Path,
    host: &mut Host,
    undo: bool,
    mut verify: impl FnMut(&Host, &mut Runtime<Ui>, &str),
) {
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watch::watching(
            &window.state,
            Arc::new(move || {
                let _ = post.send(());
            }),
        )
        .unwrap(),
    );
    host.publish(root, window, undo, |host, window| {
        verify(host, window, "queued")
    });
    verify(host, window, "written");
    let watching = window.state.watching.as_mut().unwrap();
    watching.wait_for_full(&wakes);
    watching.stop();
    let before = window.stats.commits;
    window.frame(FRAME);
    assert_eq!(window.stats.commits, before + 1);
}

fn pick_and_review(window: &mut Runtime<Ui>, root: &Path, host: &mut Host, undo: bool) {
    let mut ask = propose(window, host, undo);
    first_frame(window, root, host, undo, |host, window, state| {
        host.verify(undo, state, false, |r| ask(window, r))
    });
    let loaded = host.loaded(&window.state.workspace());
    host.verify(undo, "loaded", false, |r| ask(window, r));
    let (stage, expected) = if undo {
        ("undo", UNDONE)
    } else {
        ("apply", APPLIED)
    };
    let first = observe(window, stage, expected, true);
    loaded.drawn();
    host.verify(undo, "loaded", true, |r| ask(window, r));
    settle(window);
    let settled = observe(window, stage, expected, false);
    assert_eq!(
        first.glyphs, settled.glyphs,
        "{stage} line composition changed"
    );
    window.state.watching = None;
    window.update(Ui::close_agent);
    press(window, Key::Enter);
    check(window, expected);
}

fn open_b(root: &Path) -> Runtime<Ui> {
    let ui = Ui::open(root.to_owned(), None);
    let mut window = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    window.on_key = Some(on_key);
    window.poll = Some(poll);
    settle(&mut window);
    for letter in ["r", "u", "n"] {
        press(&mut window, Key::Text(letter.into()));
    }
    cursor(&window, "run", "a", 1);
    press(&mut window, Key::Down);
    press(&mut window, Key::Enter);
    window
}

#[test]
fn pick_to_undo() {
    let root = driver::production_project();
    let mut host = Host::new();
    let mut window = open_b(root.path());
    pick_and_review(&mut window, root.path(), &mut host, false);

    window.update(|ui, _| driver::flip(&mut ui.workspace_mut()));
    settle(&mut window);
    observe(&window, "flip", FLIPPED, false);
    window.key(KeyEvent {
        key: Key::Backspace,
        mods: Mods::default(),
    });
    window.frame(FRAME);
    observe(&window, "backspace", EDITED, true);
    settle(&mut window);
    pick_and_review(&mut window, root.path(), &mut host, true);

    press(&mut window, Key::Down);
    cursor(&window, "ru", "a", 2);
    window.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    receipts(&window.state.workspace(), 0, "");
    window.frame(FRAME);
    receipts(&window.state.workspace(), 1, "a");
    settle(&mut window);
    receipts(&window.state.workspace(), 1, "a");
}

// The Inspector layer takes pointer input until the click. Probe the keyed
// list underneath it on the very frame from which we choose the coordinate.
// Read only directly recorded crumbs and require the current draw token.
fn armed_middle(window: &Runtime<Ui>, owner: &str) -> (f32, f32) {
    check(window, APPLIED);
    assert!(window.state.inspecting.asker.is_some());
    let elements = window.elements();
    let text = |value: &str| {
        elements
            .iter()
            .find(|el| el.text.as_deref() == Some(value) && !el.exiting)
            .unwrap()
    };
    let reason = text(APPLIED.text);
    let a = text("Run A");
    let list = std::iter::successors(reason.parent, |&index| elements[index].parent)
        .map(|index| &elements[index])
        .find(|el| el.key.is_some() && a.path.starts_with(&format!("{}/", el.path)))
        .expect("common keyed list ancestor");
    let key = list.key.as_deref().unwrap();
    let points = glyph_centers(window, reason.visible);
    let revision = window
        .state
        .workspace()
        .capture_pick_revision(owner)
        .expect("armed owner");
    let crumbs = window.state.crumbs.borrow();
    let mut valid = 0;
    for (index, &(x, y)) in points.iter().enumerate() {
        let hit = window.element_at_in_with(key, x, y, Pick::new().transparent(true));
        let kind = match &hit {
            Some(p) if p.path() == reason.path => "text",
            Some(p)
                if reason
                    .path
                    .strip_prefix(p.path())
                    .is_some_and(|s| s.starts_with('/')) =>
            {
                "ancestor"
            },
            Some(_) => "other",
            None => "empty",
        };
        let recorded = hit
            .as_ref()
            .and_then(|p| p.key())
            .and_then(|k| crumbs.get(k));
        let current_b = recorded.is_some_and(|crumb| {
            crumb.owner == owner
                && crumb
                    .picked_action
                    .as_deref()
                    .is_some_and(|(stamp, target)| {
                        stamp == &revision && target.action == "demo.choose" && target.id == "b"
                    })
        });
        valid += usize::from(current_b);
        eprintln!(
            "journey_glyph,{index},{x:.2},{y:.2},{:.2},{kind},{current_b},{}",
            reason.visible[2],
            index == points.len() / 2
        );
    }
    assert_eq!(valid, points.len());
    *points.get(points.len() / 2).expect("middle glyph")
}

#[test]
fn first_frame_pick() {
    use {
        moonframe_core::{ActionPermission, CaptureGrant},
        moonframe_providers::window_agent::WindowAgent,
        serde_json::json,
    };
    const OWNER: &str = "shell/command-palette#demo";
    let root = driver::production_project();
    let mut host = Host::new();
    let mut window = open_b(root.path());
    drop(propose(&mut window, &mut host, false));
    window.update(Ui::close_agent);
    let (agent, client) = WindowAgent::new(CaptureGrant {
        owner: OWNER,
        inputs: &[],
    });
    Moonframe::new("palette")
        .window_agent(agent.with_actions(ActionPermission::Read).with_inspection())
        .configure_capture(&mut window.state);
    let (post, wakes) = mpsc::channel();
    window.state.install_agent(move |drain| {
        let _ = post.send(drain);
    });
    window.update(|ui, _| ui.inspect_for(SHELL));
    settle(&mut window);
    first_frame(&mut window, root.path(), &mut host, false, |_, _, _| {});
    let (x, y) = armed_middle(&window, OWNER);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    for frame in 1..=30 {
        window.frame(FRAME);
        if window.state.inspecting.asker.is_none() {
            let reply = client.submit(json!({"method":"picked"})).unwrap();
            assert!(!window.update_if(wakes.try_recv().unwrap()));
            let hit = reply.try_recv().unwrap();
            eprintln!("journey_click,{frame},{x:.2},{y:.2},{hit}");
            assert_eq!(hit["owner"], OWNER);
            assert_eq!(hit["item"]["action"], "demo.choose");
            assert_eq!(hit["item"]["id"], "b");
            assert_eq!(hit["item"]["disabled"], true);
            check(&window, APPLIED);
            return;
        }
    }
    panic!("inspector did not resolve the first-frame click")
}

#[test]
fn authorized_site() {
    use {
        crate::tests::{click_at, rect_of},
        driver::site,
    };
    let root = site::project(site::SOURCE);
    // An unopened gallery must not create an extra live consumer of
    // the component under review, even across both watcher reloads.
    let demos = root.path().join("components/demos");
    std::fs::create_dir(&demos).unwrap();
    std::fs::write(
        demos.join("job-card.luau"),
        r#"local card = use "job-card"
        return mod { view = function() return card { id = "sample" } end }"#,
    )
    .unwrap();
    let ui = Ui::open(root.path().to_owned(), None);
    assert!(ui.workspace().demo(site::NAME).is_none());
    let mut window = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    window.poll = Some(poll);
    let mut host = Host::job();
    settle(&mut window);
    for (undo, before, after, count) in [
        (false, "Queue task", "Schedule job", "Pending 0"),
        (true, "Schedule job", "Queue task", "Pending 1"),
    ] {
        let (agent, client) = host.arm();
        Moonframe::new("jobs")
            .window_agent(agent)
            .configure_capture(&mut window.state);
        let (post, wakes) = mpsc::channel();
        window.state.install_agent(move |drain| {
            let _ = post.send(drain);
        });
        window.update(|ui, _| ui.inspect_for(SHELL));
        settle(&mut window);
        let hit = rect_of(&window, |el| el.text.as_deref() == Some(before));
        click_at(&mut window, hit);
        let ask = |window: &mut Runtime<Ui>, request| {
            let answer = client.submit(request).unwrap();
            assert!(!window.update_if(wakes.try_recv().unwrap()));
            answer.try_recv().unwrap()
        };
        host.propose(undo, |r| ask(&mut window, r));
        let start = std::time::Instant::now();
        first_frame(
            &mut window,
            root.path(),
            &mut host,
            undo,
            |host, w, state| host.verify(undo, state, false, |r| ask(w, r)),
        );
        let loaded = host.loaded(&window.state.workspace());
        host.verify(undo, "loaded", false, |r| ask(&mut window, r));
        let _ = rect_of(&window, |el| {
            el.text.as_deref() == Some(count) && !el.exiting
        });
        let click = rect_of(&window, |el| {
            el.text.as_deref() == Some(after) && !el.exiting && el.opacity > 0.
        });
        eprintln!(
            "site_rune,undo={undo},checked_commit={},review_to_check_us={},state={count}",
            window.stats.commits,
            start.elapsed().as_micros()
        );
        loaded.drawn();
        host.verify(undo, "loaded", true, |r| ask(&mut window, r));
        window.state.watching = None;
        window.update(Ui::close_agent);
        settle(&mut window);
        click_at(&mut window, click);
        let state = window
            .state
            .workspace()
            .slot(site::OWNER)
            .unwrap()
            .state()
            .unwrap()
            .unwrap();
        assert_eq!(
            state.get("count").and_then(moonframe_core::Data::as_i64),
            Some(if undo {
                2
            } else {
                1
            })
        );
    }
    assert!(window.state.workspace().demo(site::NAME).is_none());
    window.state.workspace_mut().show_demos(true);
    let ws = window.state.workspace();
    assert!(ws.demo(site::NAME).unwrap().1.error().is_none());
    assert_eq!(
        std::fs::read_to_string(root.path().join(site::FILE)).unwrap(),
        site::SOURCE
    );
}
