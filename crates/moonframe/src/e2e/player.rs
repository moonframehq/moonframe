//! An exported window as an app of its own: the player's shell over a sent
//! window and a real store, whose saves a test can make fail.

use {
    super::*,
    crate::player,
    gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode},
    moonframe_core::{Persist as _, entries::Entries},
    moonframe_store::durable::{DurableHandle, DurableStore, SaveStatus},
    std::{
        collections::BTreeMap,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

const SHELL: &str = include_str!("../../../../apps/simple-player/main.luau");
const KEY: &str = "mod:received:app#shown";

const COUNTER: &str = r#"
return mod {
	init = function(previous) return previous or { count = 0 } end,
	update = function(state) state.count += 1 end,
	view = function(state, app, props)
		return ui.row {
			class = if props.shown and props.alone then "count" else "not-shown",
			msg = "add",
			ui.text(`count {state.count}`),
		}
	end,
}
"#;

struct Files {
    sent: TempDir,
    store: TempDir,
}

impl Files {
    fn new(source: &str) -> Self {
        let files = Self {
            sent: tempfile::tempdir().unwrap(),
            store: tempfile::tempdir().unwrap(),
        };
        std::fs::write(files.sent.path().join("main.luau"), source).unwrap();
        files
    }

    fn database(&self) -> PathBuf {
        self.store.path().join("state.sqlite")
    }

    fn opened(&self) -> moonframe_store::durable::DurablePersist {
        let mut store = DurableStore::open(&self.database()).unwrap();
        store.initialize("received:app", &BTreeMap::new()).unwrap();
        store.preload().unwrap()
    }

    fn kept(&self) -> Option<String> {
        self.opened().state(KEY).map(|kept| format!("{kept:?}"))
    }

    /// Runs `sql` beside the app.
    fn meddle(&self, sql: &str) {
        let beside = rusqlite::Connection::open(self.database()).unwrap();
        beside.busy_timeout(Duration::from_secs(5)).unwrap();
        beside.execute_batch(sql).unwrap();
    }

    fn refuse_saves(&self) {
        self.meddle(
            "CREATE TRIGGER no BEFORE INSERT ON state BEGIN SELECT RAISE(ABORT, 'disk full'); END;
             CREATE TRIGGER nor BEFORE UPDATE ON state BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        );
    }

    fn take_saves(&self) {
        self.meddle("DROP TRIGGER no; DROP TRIGGER nor;");
    }

    /// The player's window on them, and its saving.
    fn open<'a>(&self, cx: &'a mut TestAppContext) -> (Window<'a>, DurableHandle) {
        // The store answers from a thread of its own.
        cx.executor().allow_parking();
        let register = |entries: &Entries| {
            entries.add_received("app", self.sent.path()).unwrap();
            entries.set_on_mount(["received:app".to_owned()]);
        };
        let entries = Entries::default();
        register(&entries);
        let dir = folder("");
        std::fs::write(dir.path().join("main.luau"), SHELL).unwrap();
        let persist = self.opened();
        let handle = persist.handle();
        let mut workspace = crate::capabilities::open_for_window(
            entries.apply(dir.path().to_owned().into()),
            false,
            Some(Box::new(persist)),
        );
        workspace.set_visible_mods_only(true);
        let mut window = open_with_root(
            cx,
            workspace,
            dir,
            Registry::default(),
            Natives::default(),
            Root::new,
        );
        // The hub this opens with has its own.
        register(&(window.app).read_with(window.cx, |app, cx| app.entries_for_tests(cx)));
        let (watched, app) = (handle.clone(), window.app.clone());
        window.cx.update(|window, cx| {
            player::watch(watched, app, window.window_handle(), cx);
        });
        window.settle();
        (window, handle)
    }
}

/// Waits for what comes from the store's thread.
fn until(window: &mut Window<'_>, what: &str, mut done: impl FnMut(&mut Window<'_>) -> bool) {
    let started = Instant::now();
    loop {
        window.settle();
        if done(window) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "never {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn asks(window: &mut Window<'_>) {
    until(window, "asked", |window| window.cx.has_pending_prompt());
}

/// Whether the store took its last edit, as it does right before the app
/// quits: the test platform has no process to end.
fn closed(files: &Files, handle: &DurableHandle) -> bool {
    let (sender, receiver) = std::sync::mpsc::channel();
    handle.finish(move |status| drop(sender.send(status)));
    let status = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
    files.database().exists() && status == SaveStatus::Saved
}

#[gpui_kit::test]
fn the_window_is_shown_alone_and_keeps_its_records(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    window.click("count");
    window.click("count");
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| {
        assert_eq!(app.workspace.problems(), Vec::new());
        // The copy on screen is the only one that runs.
        assert!(app.workspace.slot("received:app#shown").is_some());
        assert!(
            app.workspace
                .slot("received:app")
                .is_none_or(|slot| slot.view().is_none())
        );
    });
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    assert!(!window.cx.has_pending_prompt());
    assert!(closed(&files, &handle));
    let kept = files.kept().unwrap();
    assert!(kept.contains('2'), "{kept}");
}

#[gpui_kit::test]
fn there_is_no_second_window(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, _handle) = files.open(cx);
    let windows = |window: &mut Window<'_>| window.cx.update(|_, cx| cx.windows().len());
    let before = windows(&mut window);
    window.cx.update(|_, cx| crate::app::open_main_window(cx));
    window.settle();
    assert_eq!(windows(&mut window), before);
    // Nor does its About say what draws it.
    assert_eq!(window.cx.update(|_, cx| player::renderer(cx)), "");
}

#[gpui_kit::test]
fn a_failed_save_pauses_editing_until_it_is_saved(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    files.refuse_saves();
    window.click("count");
    asks(&mut window);
    let (message, detail) = window.cx.pending_prompt().unwrap();
    assert!(message.contains("not saved"), "{message}");
    assert!(detail.contains("disk full"), "{detail}");
    // Still no room: it asks again.
    window.cx.simulate_prompt_answer("Try Again");
    asks(&mut window);
    files.take_saves();
    window.cx.simulate_prompt_answer("Try Again");
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    assert!(!window.cx.has_pending_prompt());
    window.click("count");
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    assert!(closed(&files, &handle));
    assert!(files.kept().unwrap().contains('2'));
}

#[gpui_kit::test]
fn quitting_waits_for_the_last_save(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    files.refuse_saves();
    window.click("count");
    asks(&mut window);
    // Another way out than the question, as a signal: it stays, asking.
    window.cx.update(|_, cx| crate::app::guard::quit(cx));
    window.settle();
    assert!(window.cx.has_pending_prompt());
    files.take_saves();
    window.cx.simulate_prompt_answer("Try Again");
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    assert!(closed(&files, &handle));
    assert!(files.kept().unwrap().contains('1'));
}

#[gpui_kit::test]
fn closing_the_window_saves_first(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    window.click("count");
    assert!(!window.cx.simulate_close(), "it closes before it saved");
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    assert!(closed(&files, &handle));
    assert!(files.kept().unwrap().contains('1'));
}

#[gpui_kit::test]
fn quitting_without_saving_leaves_the_records_as_they_were(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    window.click("count");
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    files.refuse_saves();
    window.click("count");
    asks(&mut window);
    window.cx.simulate_prompt_answer("Quit Without Saving");
    until(&mut window, "closed", |_| closed(&files, &handle));
    assert!(!window.cx.has_pending_prompt());
    drop(window);
    files.take_saves();
    let kept = files.kept().unwrap();
    assert!(kept.contains('1') && !kept.contains('2'), "{kept}");
}

#[gpui_kit::test]
fn a_window_that_does_not_load_is_a_problem(cx: &mut TestAppContext) {
    for (source, said) in [
        (
            r#"local card = use "no-such-component"
return mod { view = function() return card {} end }"#,
            "no-such-component",
        ),
        ("return mod { view = ", "syntax error"),
    ] {
        let files = Files::new(source);
        let (window, _handle) = files.open(cx);
        let app = window.app.clone();
        let problem = app.read_with(window.cx, |app, _| player::unloaded(&app.workspace));
        let problem = problem.expect("it says so");
        assert!(problem.message.contains(said), "{problem:?}");
    }
}

#[test]
fn a_provider_is_refused_wherever_it_is() {
    let dir = folder("");
    let entries = Entries::default();
    let roots = || entries.apply(dir.path().to_owned().into());
    assert_eq!(player::refuse_providers(&roots(), &entries), Ok(()));
    let sent = tempfile::tempdir().unwrap();
    std::fs::write(sent.path().join("main.luau"), COUNTER).unwrap();
    std::fs::create_dir(sent.path().join("provider")).unwrap();
    entries.add_received("app", sent.path()).unwrap();
    assert!(player::refuse_providers(&roots(), &entries).is_err());
    std::fs::remove_dir(sent.path().join("provider")).unwrap();
    assert_eq!(player::refuse_providers(&roots(), &entries), Ok(()));
    let provider = dir.path().join("providers/clock");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(provider.join("provider.toml"), "command = \"clock\"\n").unwrap();
    let refused = player::refuse_providers(&roots(), &entries).unwrap_err();
    assert!(refused.message.contains("clock"), "{refused:?}");
}

/// Anything still due while nothing happens would run again and again: an
/// idle hour asks for no frame and leaves the store alone.
#[gpui_kit::test]
fn an_idle_window_draws_nothing(cx: &mut TestAppContext) {
    let files = Files::new(COUNTER);
    let (mut window, handle) = files.open(cx);
    until(&mut window, "saved", |_| {
        handle.status() == SaveStatus::Saved
    });
    let app = window.app.clone();
    let notified = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = notified.clone();
    let _watching = window
        .cx
        .update(|_, cx| cx.observe(&app, move |_, _| seen.set(seen.get() + 1)));
    for _ in 0..600 {
        window.cx.executor().advance_clock(Duration::from_secs(6));
        window.cx.run_until_parked();
    }
    assert_eq!(notified.get(), 0);
}

#[gpui_kit::test]
fn a_problem_is_said_in_a_window_of_its_own(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let problem = player::Problem::new("It is broken.").with_fix(Some("Get another."));
        player::show_problem(problem, |window, _| assert!(window.is_ok()), cx);
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    let mut cx = VisualTestContext::from_window(windows[0], cx);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("problem-quit").is_some());
    // As the system is, which the test platform says is light.
    cx.update(|_, cx| assert!(!cx.theme().is_dark()));
}
