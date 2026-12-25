#[path = "../../../../moonframe/examples/review/scale.rs"]
mod study;
use {
    crate::{
        Moonframe, Ui, on_key, poll,
        tests::{FRAME, click_at, rect_of, settle},
        view, watch,
    },
    rune::{Env, Runtime},
    std::{
        sync::{Arc, mpsc},
        time::Duration,
    },
};

#[test]
#[ignore = "isolated scale study, see plans/review-scale.md"]
fn review_scale() {
    let case = study::Case::current();
    let dir = case.project();
    let path = dir.path().join(study::FILE);
    let mut ui = Ui::open(dir.path().to_owned(), None);
    let (post, replies) = mpsc::channel();
    let (agent, pipe) = case.connect(dir.path(), move |line| post.send(line).unwrap());
    Moonframe::new("inbox-review")
        .window_agent(agent)
        .configure_capture(&mut ui);
    let (post, wakes) = mpsc::channel();
    ui.install_agent(move |drain| post.send(drain).unwrap());
    let mut w = Runtime::new(ui, view, (1760., 1080.), Env::new(true, 1.));
    w.poll = Some(poll);
    w.on_key = Some(on_key);
    settle(&mut w);
    let (post, events) = mpsc::channel();
    let watch = move |ui: &Ui| {
        let post = post.clone();
        watch::watching(
            ui,
            Arc::new(move || {
                let _ = post.send(());
            }),
        )
    };
    w.state.watching = watch(&w.state);
    case.journey(
        &mut w,
        (&path, pipe),
        |w, count| {
            for _ in 0..count {
                assert!(!w.update_if(wakes.recv_timeout(Duration::from_secs(5)).unwrap()));
            }
            let answer = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(wakes.try_recv().is_err());
            answer
        },
        |w, name| {
            let b = rect_of(w, |el| el.text.as_deref() == Some(name));
            click_at(w, b);
            settle(w);
        },
        |w| {
            w.state.watching.as_mut().unwrap().wait_and_stop(&events);
            let before = w.stats.commits;
            w.frame(FRAME);
            assert!(w.stats.commits > before);
            settle(w);
            while events.try_recv().is_ok() {}
            w.state.watching = watch(&w.state);
        },
        |w, selected, prefix| case.check(&w.state.workspace(), selected, prefix),
    );
}
