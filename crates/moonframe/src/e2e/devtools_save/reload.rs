//! Cmd-S through the real filesystem watcher, debounce and next GPUI draw.
use {
    crate::e2e::{
        TestAppContext, Window,
        devtools_save::{
            EDITOR, SAVE, WAIT, check, control, open_source, position, shell, source_of,
        },
    },
    futures::StreamExt as _,
    gpui_kit::{AppContext as _, px},
    moonframe_core::{DEVTOOLS, SHELL, ShellReload},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::mpsc,
        time::Instant,
    },
};

fn visible_shell(w: &Window<'_>, version: &str) {
    let text = control(w, &format!("text {version:?}"));
    assert_eq!(text.visible, text.bounds);
    assert!(text.visible.size.width > px(0.) && text.visible.size.height > px(0.));
    w.cx.read_entity(&w.app, |app, _| {
        assert_eq!(source_of(&text, &app.workspace).0, SHELL);
    });
}

fn check_receipt(w: &Window<'_>, saved: bool) {
    w.cx.read_entity(&w.app, |app, _| {
        let state = app
            .workspace
            .slot(DEVTOOLS)
            .unwrap()
            .state()
            .unwrap()
            .unwrap();
        let source = state.get("source").unwrap();
        assert!(source.get("ticket").is_none());
        assert!(source.get("saving").is_none());
        if saved {
            assert_eq!(source.get("status").unwrap().as_str(), Some("Saved"));
            assert!(source.get("error").is_none());
        } else {
            assert!(source.get("status").is_none());
            assert!(
                source
                    .get("error")
                    .unwrap()
                    .as_str()
                    .is_some_and(|msg| !msg.is_empty())
            );
        }
    });
}

// Synchronize a burst on real watcher callbacks before driving the GPUI
// executor. Ignore duplicate notifications and the temporary rename path.
pub(super) fn wait_for_change(events: &mpsc::Receiver<PathBuf>, file: &Path) {
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if events.recv_timeout(remaining).unwrap() == file {
            return;
        }
    }
}

// With parking enabled the test executor advances the production debounce
// timer by real time spent parked. Only an entity notification wakes us.
fn wait_for_shell(w: &mut Window<'_>, expected: &str) {
    let foreground = w.cx.foreground_executor().clone();
    foreground.block_test(w.cx.condition(&w.app, |app, _| {
        app.workspace
            .slot(SHELL)
            .and_then(|slot| slot.meta())
            .and_then(|meta| meta.title.as_deref())
            == Some(expected)
    }));
}

#[gpui_kit::test]
fn save_reloads_the_first_frame_without_losing_the_next_key(cx: &mut TestAppContext) {
    watched_save(cx, None);
}

#[gpui_kit::test]
fn a_replacement_after_the_receipt_wins_the_reload_but_not_the_draft(cx: &mut TestAppContext) {
    watched_save(cx, Some("replacement"));
}

fn watched_save(cx: &mut TestAppContext, replacement: Option<&str>) {
    let (mut w, session) = open_source(cx);
    let file = w._folder.path().join("main.luau");
    w.click_at(control(&w, EDITOR).visible.center());
    position(&mut w);
    w.cx.simulate_keystrokes("x");
    check(&w, &session, "private", "xprivate");
    visible_shell(&w, "private");
    let (events, mut reloads) = w.app.update(w.cx, |app, cx| {
        app.watch_source_reload(file.clone(), cx).unwrap()
    });
    session.resume();
    let start = Instant::now();
    w.cx.simulate_keystrokes(SAVE);
    w.cx.simulate_keystrokes("y");
    let wake = session.wakes.recv_timeout(WAIT).unwrap();
    w.cx.run_until_parked();
    check_receipt(&w, true);
    let receipt = Instant::now();
    assert_eq!(fs::read_to_string(&file).unwrap(), shell("xprivate"));
    check(&w, &session, "xprivate", "xyprivate");
    visible_shell(&w, "private");

    // Wait for the watch thread to prepare the first version so these
    // writes cannot collapse into just one OS event.
    if let Some(version) = replacement {
        wait_for_change(&events, &file);
        let other = file.with_extension("pending");
        fs::write(&other, shell(version)).unwrap();
        fs::rename(other, &file).unwrap();
        wait_for_change(&events, &file);
    }
    let expected = replacement.unwrap_or("xprivate");

    wait_for_shell(&mut w, expected);
    let drawn = Instant::now();
    // The system may tell of the first version twice, and the replacement only
    // once that one was loaded: the last reload applied is the one on screen.
    let (event, began, ended, frame, _) = std::iter::from_fn(|| reloads.try_recv().ok())
        .filter(|(.., outcome)| *outcome == ShellReload::Applied)
        .last()
        .unwrap();
    assert!(start <= wake && wake <= receipt && receipt <= began);
    assert!(start <= event && event <= began && began <= ended && ended <= drawn);
    assert_eq!(
        w.cx.read_entity(&w.app, |app, _| app.inspector.frame()),
        frame + 1
    );
    visible_shell(&w, expected);
    assert_eq!(fs::read_to_string(&file).unwrap(), shell(expected));
    check(&w, &session, "xprivate", "xyprivate");
    eprintln!(
        "save_us shell={expected} worker_wake={} receipt_checked={} event={} reload_start={} reload_end={} frame={}",
        (wake - start).as_micros(),
        (receipt - start).as_micros(),
        (event - start).as_micros(),
        (began - start).as_micros(),
        (ended - start).as_micros(),
        (drawn - start).as_micros()
    );
}

#[gpui_kit::test]
fn a_shell_change_cannot_hide_a_pending_stylesheet_reload(cx: &mut TestAppContext) {
    let (mut w, session) = open_source(cx);
    let style = w._folder.path().join("style.luau");
    let file = w._folder.path().join("main.luau");
    let (events, mut reloads) = w.app.update(w.cx, |app, cx| {
        assert_ne!(app.workspace.stylesheet().font_size, Some(19.));
        app.watch_source_reload(style.clone(), cx).unwrap()
    });
    fs::write(&style, "return style { font_size = 19 }").unwrap();
    wait_for_change(&events, &style);
    fs::write(&file, shell("mixed")).unwrap();
    wait_for_change(&events, &file);
    wait_for_shell(&mut w, "mixed");
    let (_, _, _, frame, outcome) = reloads.try_recv().unwrap();
    assert_eq!(outcome, ShellReload::Full);
    w.cx.read_entity(&w.app, |app, _| {
        assert_eq!(app.inspector.frame(), frame + 1);
        assert_eq!(app.workspace.stylesheet().font_size, Some(19.));
    });
    visible_shell(&w, "mixed");
    check(&w, &session, "private", "private");
}

#[gpui_kit::test]
fn identical_source_does_not_redraw_the_window(cx: &mut TestAppContext) {
    let (w, _session) = open_source(cx);
    let file = w._folder.path().join("main.luau");
    let (_, mut reloads) = w.app.update(w.cx, |app, cx| {
        app.watch_source_reload(file.clone(), cx).unwrap()
    });
    let other = file.with_extension("pending");
    fs::write(&other, shell("private")).unwrap();
    fs::rename(other, file).unwrap();
    // A no-op should not notify the window. Wait on the actual watcher
    // delivery instead, then drain any scheduled redraw.
    let foreground = w.cx.foreground_executor().clone();
    let (_, _, _, frame, outcome) = foreground.block_test(reloads.next()).unwrap();
    assert_eq!(outcome, ShellReload::Unchanged);
    w.cx.run_until_parked();
    assert_eq!(
        w.cx.read_entity(&w.app, |app, _| app.inspector.frame()),
        frame
    );
    visible_shell(&w, "private");
}

#[gpui_kit::test]
fn failed_rename_keeps_the_draft_available_for_retry(cx: &mut TestAppContext) {
    let (mut w, session) = open_source(cx);
    let file = w._folder.path().join("main.luau");
    let backup = file.with_extension("previous");
    w.click_at(control(&w, EDITOR).visible.center());
    position(&mut w);
    w.cx.simulate_keystrokes("x");
    // A directory at the target prevents the real atomic rename, even as root.
    fs::rename(&file, &backup).unwrap();
    fs::create_dir(&file).unwrap();
    session.resume();
    w.cx.simulate_keystrokes(SAVE);
    session.wait(&w);
    check_receipt(&w, false);
    check(&w, &session, "private", "xprivate");
    visible_shell(&w, "private");
    assert!(file.is_dir());
    assert_eq!(fs::read_to_string(&backup).unwrap(), shell("private"));
    fs::remove_dir(&file).unwrap();
    fs::rename(backup, &file).unwrap();
    session.resume();
    w.cx.simulate_keystrokes(SAVE);
    session.wait(&w);
    check_receipt(&w, true);
    assert_eq!(fs::read_to_string(file).unwrap(), shell("xprivate"));
    check(&w, &session, "xprivate", "xprivate");
}
