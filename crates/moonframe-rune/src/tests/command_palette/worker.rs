#[expect(
    dead_code,
    reason = "reuse the mounted fixture without its synchronous driver or relay"
)]
mod study {
    use crate::tests::command_palette::driver::ReviewWindow;
    include!("../../../../moonframe/src/e2e/palette_mounted.rs");
    include!("../../../../moonframe/src/e2e/palette_worker.rs");
}
use {
    crate::{
        Ui, on_key, poll,
        tests::{FRAME, click_at, command_palette::press, settle},
        view, watch,
    },
    rune::{Env, Key, Runtime},
    serde_json::json,
    std::sync::{Arc, mpsc},
    study::Phase,
};

fn visible(w: &Runtime<Ui>, label: &str) -> [f32; 4] {
    let elements = w.elements();
    let mut drawn = elements
        .iter()
        .filter(|el| el.text.as_deref() == Some(label) && !el.exiting && el.opacity > 0.);
    let hit = drawn.next().unwrap_or_else(|| panic!("missing {label}"));
    assert!(drawn.next().is_none());
    let [x, y, width, height] = hit.visible;
    assert!(
        width > 0.
            && height > 0.
            && x >= 0.
            && y >= 0.
            && x + width <= 1760.
            && y + height <= 1080.
    );
    hit.visible
}

#[test]
fn worker_review() {
    let dir = study::project();
    let ui = Ui::open(dir.path().to_owned(), None);
    let mut window = Runtime::new(ui, view, (1760., 1080.), Env::new(true, 1.));
    window.poll = Some(poll);
    window.update(|ui, _| study::open(&mut ui.workspace_mut()));
    settle(&mut window);
    window.on_key = Some(on_key);
    for letter in ["z", "z", "q"] {
        press(&mut window, Key::Text(letter.into()));
    }
    for (phase, stale) in study::STEPS {
        if phase == Phase::Undo {
            press(&mut window, Key::Text("-more".into()));
        }
        let capture = study::arm(&mut window.state.workspace_mut());
        window.update(|ui, _| ui.inspect_for(moonframe_core::SHELL));
        settle(&mut window);
        let hit = visible(&window, phase.before());
        click_at(&mut window, hit);
        let (post, events) = mpsc::channel();
        window.state.watching = Some(
            watch::watching(
                &window.state,
                Arc::new(move || {
                    let _ = post.send(());
                }),
            )
            .unwrap(),
        );

        let start = std::time::Instant::now();
        let approved = study::worker(&mut window, dir.path(), (phase, stale), capture(), |w| {
            press(w, Key::Text("x".into()))
        });

        if approved {
            window
                .state
                .watching
                .as_mut()
                .unwrap()
                .wait_and_stop(&events);
            let before = window.stats.commits;
            window.frame(FRAME);
            assert!(window.stats.commits > before);
            study::assert_open(&window.state.workspace());
        }
        window.state.watching = None;
        settle(&mut window);
        study::assert_open(&window.state.workspace());
        let revision = study::loaded(&window.state.workspace(), phase, approved);
        {
            let fields = window.state.fields.borrow();
            let field = &fields["palette/command-palette#main:query"].edit;
            assert!(field.focused);
            assert_eq!(field.text, study::expected(phase));
        }
        let label = if approved {
            phase.after()
        } else {
            phase.before()
        };
        eprintln!(
            "worker_draw {}",
            json!({"label":label,"revision":revision,"before":hit,"visible":visible(&window,label),"open":true,"focused":true,"commit":window.stats.commits,"through_draw_us":start.elapsed().as_micros()})
        );
    }
}
