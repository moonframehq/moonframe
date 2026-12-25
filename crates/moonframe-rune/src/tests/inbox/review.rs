//! Exercise both authored component patches through Rune's real watcher.
#[path = "../../../../moonframe/src/e2e/inbox_review.rs"]
mod inbox_review;

use {
    crate::{
        Ui, poll,
        tests::{FRAME, click_at, rect_of, settle},
        view, watch,
    },
    inbox_review::{Change, Phase, Trial, effects, populate, project},
    rune::{Env, Runtime},
    std::{
        path::Path,
        sync::{Arc, mpsc},
        time::Instant,
    },
};

fn observe(window: &Runtime<Ui>, trial: &Trial, phase: Phase, stage: &str) {
    phase.check(&window.state.workspace());
    let elements = window.elements();
    let mut counts = Vec::new();
    for (side, labels) in phase.labels().into_iter().enumerate() {
        let mut snippets = Vec::new();
        for el in &elements {
            let [x, y, w, h] = el.visible;
            if (x < 360.) != (side == 0) || w <= 0. || h <= 0. || el.opacity <= 0. {
                continue;
            }
            let Some(text) = el.text.as_deref() else {
                continue;
            };
            if !(text.starts_with("Draft: ")
                || text == "Unsent draft"
                || text == "You: On my way"
                || text == "Bring lunch")
            {
                continue;
            }
            assert!(!el.exiting);
            assert_eq!(el.visible, el.rect);
            // At 1x, glyph centers and element bounds share coordinates.
            // The element width animates, so also measure the whole line
            // in its pane. In both cases respect the instance's own clip.
            let mut inside = 0;
            let mut line = 0;
            for i in &window.instances {
                if !rune::compose::is_glyph(i) || i.fill[3] <= 0. {
                    continue;
                }
                let [a, b, width, height] = i.rect;
                let [l, t, r, d] = i.clip;
                let (cx, cy) = (a + width / 2., b + height / 2.);
                let right = if side == 0 {
                    360.
                } else {
                    720.
                };
                if (x..right).contains(&cx)
                    && (y..y + h).contains(&cy)
                    && (l..r).contains(&cx)
                    && (t..d).contains(&cy)
                {
                    line += 1;
                    inside += usize::from(cx < x + w);
                }
            }
            let expected = text.split_whitespace().map(str::len).sum::<usize>();
            assert_eq!(line, expected, "{stage} {text}");
            if stage == "settled" {
                assert_eq!(inside, expected);
            }
            counts.push((w, inside, line));
            snippets.push(text);
        }
        assert_eq!(snippets, labels);
    }
    eprintln!(
        "inbox_native,Rune,{},{phase:?},{stage},{},{:?},{counts:?}",
        trial.arm,
        window.stats.commits,
        phase.labels()
    );
}

fn publish(window: &mut Runtime<Ui>, root: &Path, trial: &Trial, change: Change) {
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watch::watching(
            &window.state,
            Arc::new(move || {
                let _ = post.send(Instant::now());
            }),
        )
        .unwrap(),
    );
    let start = Instant::now();
    trial.publish(root, &window.state.workspace(), change);
    let receipt = Instant::now();
    let wake = window
        .state
        .watching
        .as_mut()
        .unwrap()
        .wait_and_stop(&wakes);
    let commits = window.stats.commits;
    let begin = Instant::now();
    window.frame(FRAME);
    let first = Instant::now();
    assert_eq!(window.stats.commits, commits + 1);
    observe(window, trial, change.result(), "first");
    settle(window);
    let settled = Instant::now();
    observe(window, trial, change.result(), "settled");
    let us = |t: Instant| (t - start).as_micros();
    eprintln!(
        "inbox_native_us,Rune,{},{change:?},{},{},{},{},{}",
        trial.arm,
        us(receipt),
        us(wake),
        us(begin),
        us(first),
        us(settled)
    );
    window.state.watching = None;
}

fn run(trial: Trial) {
    let dir = project(&trial.starter);
    let ui = Ui::open(dir.path().to_owned(), None);
    populate(&mut ui.workspace_mut());
    let mut window = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    window.poll = Some(poll);
    settle(&mut window);
    for (left, name) in [(true, "Ari"), (false, "Bea")] {
        let rect = rect_of(&window, |el| {
            el.text.as_deref() == Some(name) && (el.rect[0] < 360.) == left
        });
        click_at(&mut window, rect);
    }
    assert_eq!(window.state.workspace_mut().take_outbox(), effects());
    window.update(|ui, _| trial.reject_stale(dir.path(), &mut ui.workspace_mut(), Change::Apply));
    settle(&mut window);
    observe(&window, &trial, Phase::Initial, "settled");
    publish(&mut window, dir.path(), &trial, Change::Apply);
    window.update(|ui, _| trial.reject_stale(dir.path(), &mut ui.workspace_mut(), Change::Undo));
    settle(&mut window);
    observe(&window, &trial, Phase::Newer, "settled");
    publish(&mut window, dir.path(), &trial, Change::Undo);
}

#[test]
fn ordinary() {
    run(Trial::ordinary());
}

#[test]
fn declarative() {
    run(Trial::declarative());
}
