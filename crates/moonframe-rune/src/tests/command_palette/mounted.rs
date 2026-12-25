mod study {
    use crate::tests::command_palette::driver::ReviewWindow;
    include!("../../../../moonframe/src/e2e/palette_mounted.rs");
}
use {
    crate::{
        Ui, poll,
        tests::{FRAME, click_at, settle},
        view, watch,
    },
    rune::{Env, Runtime},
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
fn mounted_review() {
    let dir = study::project();
    let ui = Ui::open(dir.path().to_owned(), None);
    let mut window = Runtime::new(ui, view, (1760., 1080.), Env::new(true, 1.));
    window.poll = Some(poll);
    window.update(|ui, _| study::start(&mut ui.workspace_mut()));
    settle(&mut window);
    for phase in study::phases() {
        if phase == Phase::Undo {
            window.update(|ui, _| study::search(&mut ui.workspace_mut(), phase));
            settle(&mut window);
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
        let approved = study::review(&mut window, dir.path(), "rune", phase, capture());
        let mut reopened = false;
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
            window.update(|ui, _| reopened = study::reopen(&mut ui.workspace_mut(), phase));
        }
        window.state.watching = None;
        settle(&mut window);
        let revision = study::loaded(&window.state.workspace(), phase, approved);
        let label = if approved {
            phase.after()
        } else {
            phase.before()
        };
        eprintln!(
            "mounted_draw {}",
            json!({"label":label,"revision":revision,"before":hit,"visible":visible(&window,label),"reopened":reopened,"commit":window.stats.commits,"through_draw_us":start.elapsed().as_micros()})
        );
        if phase == Phase::Apply && !approved {
            break;
        }
    }
}
