#[path = "../../../../moonframe/examples/inbox_review/harness.rs"]
mod harness;
use {
    crate::{
        Moonframe, Ui, on_key, poll,
        tests::{FRAME, click_at, rect_of, settle},
        view, watch,
    },
    rune::{Env, Runtime},
    serde_json::json,
    std::{
        sync::{Arc, mpsc},
        time::Duration,
    },
};

#[test]
fn interactive_review() {
    let dir = harness::project().unwrap();
    let path = dir.path().join(harness::FILE);
    let mut ui = Ui::open(dir.path().to_owned(), None);
    let (post, replies) = mpsc::channel();
    let (agent, pipe) = harness::connect(dir.path(), move |line| post.send(line).unwrap());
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
    harness::journey(
        &mut w,
        &path,
        pipe,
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
        |w, id, label| {
            harness::selected(&w.state.workspace(), id);
            let elements = w.elements();
            let mut hits = elements
                .iter()
                .filter(|el| el.text.as_deref() == Some(label) && !el.exiting && el.opacity > 0.);
            let b = hits.next().expect("visible label").visible;
            assert!(hits.next().is_none());
            json!({"visible":b,"draw":w.stats.commits})
        },
    );
}
