#[path = "../../../../moonframe/examples/cairn_review/harness.rs"]
mod harness;
use {
    crate::{
        Moonframe, Ui, on_key, poll,
        tests::{FRAME, command_palette::press, settle},
        view, watch,
    },
    rune::{Env, Key, Runtime},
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
    Moonframe::new("cairn-review")
        .window_agent(agent)
        .configure_capture(&mut ui);
    let (post, wakes) = mpsc::channel();
    ui.install_agent(move |drain| post.send(drain).unwrap());
    let mut w = Runtime::new(ui, view, (1760., 1080.), Env::new(true, 1.));
    w.poll = Some(poll);
    w.on_key = Some(on_key);
    w.update(|ui, _| {
        ui.workspace_mut()
            .send(moonframe_core::SHELL, "palette", "open".into())
    });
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
        |w, text| press(w, Key::Text(text.into())),
        |w| {
            w.state.watching.as_mut().unwrap().wait_and_stop(&events);
            let before = w.stats.commits;
            w.frame(FRAME);
            assert!(w.stats.commits > before);
            settle(w);
            while events.try_recv().is_ok() {}
            w.state.watching = watch(&w.state);
        },
        |w, query, label| {
            harness::check(&w.state.workspace(), query);
            let fields = w.state.fields.borrow();
            let field = &fields["palette/command-palette#main:query"].edit;
            assert!(field.focused);
            assert_eq!(field.text, query);
            let elements = w.elements();
            let mut hits = elements
                .iter()
                .filter(|el| el.text.as_deref() == Some(label) && !el.exiting && el.opacity > 0.);
            let b = hits.next().expect("visible label").visible;
            assert!(hits.next().is_none());
            json!({"label":label,"query_bytes":query.len(),"focused":true,"visible":b,"draw":w.stats.commits})
        },
    );
}
