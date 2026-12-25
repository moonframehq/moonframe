//! Same keyboard navigation, live inspection and reviewed source as GPUI.
#[path = "../../../../moonframe/src/e2e/files_vision.rs"]
mod driver;

use {
    crate::{
        Moonframe, Ui, on_key, poll,
        tests::{FRAME, click_at, folder, open, rect_of, settle},
        watch,
    },
    moonframe_core::SHELL,
    rune::{Key, KeyEvent, Mods, Runtime},
    std::{
        sync::{Arc, mpsc},
        time::Instant,
    },
};

fn observe(w: &Runtime<Ui>, newer: bool, sizes: bool) -> [f32; 4] {
    driver::state(&w.state.workspace(), newer);
    let elements = w.elements();
    assert!(
        elements
            .iter()
            .any(|el| el.role == "textbox" && el.focused && !el.exiting)
    );
    let label = |name: &str| {
        let mut matches = elements.iter().filter(|el| {
            el.text.as_deref() == Some(name)
                && el.opacity > 0.
                && el.visible[2] > 0.
                && el.visible[3] > 0.
        });
        let el = matches.next()?;
        assert!(matches.next().is_none());
        assert!(!el.exiting);
        assert!(el.visible[0] + el.visible[2] <= 239.);
        Some(el.visible)
    };
    let main = label("main.rs").unwrap();
    assert_eq!(label("12 KB").is_some(), sizes);
    assert_eq!(label("notes.txt").is_some(), newer);
    assert_eq!(label("case.rs").is_some(), newer);
    main
}

fn keys(w: &mut Runtime<Ui>, sequence: impl IntoIterator<Item = Key>) {
    for key in sequence {
        w.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        settle(w);
    }
}

#[test]
fn explain_preview_and_undo() {
    let dir = driver::project(folder(driver::SHELL));
    let mut w = open(dir.path());
    w.poll = Some(poll);
    w.on_key = Some(on_key);
    w.update(|ui, _| {
        ui.workspace_mut().set_host("files", driver::files());
    });
    settle(&mut w);
    let field = rect_of(&w, |el| el.role == "textbox");
    click_at(&mut w, field);
    keys(&mut w, [Key::Down, Key::Down, Key::Down, Key::Enter]);
    let mut previous = None;
    for undo in [false, true] {
        if undo {
            // Ordinary row clicks move focus away from Rune's text input.
            // Expand both folders from the filter, then select their first child.
            keys(&mut w, [
                Key::Down,
                Key::Enter,
                Key::Down,
                Key::Down,
                Key::Enter,
                Key::Up,
                Key::Enter,
            ]);
        }
        let (session, agent, client) = driver::Session::arm(previous.take());
        Moonframe::new("files")
            .window_agent(agent)
            .configure_capture(&mut w.state);
        let (post, wakes) = mpsc::channel();
        w.state.install_agent(move |drain| {
            let _ = post.send(drain);
        });
        let rect = observe(&w, undo, undo);
        w.update(|ui, _| ui.inspect_for(SHELL));
        settle(&mut w);
        assert!(w.state.inspecting.asker.is_some());
        click_at(&mut w, rect);
        assert!(w.state.inspecting.asker.is_none());
        let ask = |w: &mut Runtime<Ui>, request| {
            let reply = client.submit(request).unwrap();
            assert!(!w.update_if(wakes.try_recv().unwrap()));
            reply.try_recv().unwrap()
        };
        let commits = w.stats.commits;
        let proposal = session.propose(|req| ask(&mut w, req));
        assert_eq!(w.stats.commits, commits);
        observe(&w, undo, undo);
        let (post, signals) = mpsc::channel();
        w.state.watching = Some(
            watch::watching(
                &w.state,
                Arc::new(move || {
                    let _ = post.send(());
                }),
            )
            .unwrap(),
        );
        let start = Instant::now();
        let (written, next) = session.publish(dir.path(), &w.state.workspace());
        previous = next;
        w.state.watching.as_mut().unwrap().wait_and_stop(&signals);
        w.frame(FRAME);
        assert!(w.stats.commits > commits);
        settle(&mut w);
        observe(&w, undo, !undo);
        driver::confirm(&w.state.workspace(), written);
        eprintln!(
            "vision_draw,Rune,undo={undo},settled_us={}",
            start.elapsed().as_micros()
        );
        driver::verify(&proposal, |req| ask(&mut w, req));
        w.state.watching = None;
        w.update(Ui::close_agent);
    }
    keys(&mut w, [Key::Down]);
    driver::after_down(&w.state.workspace());
}
