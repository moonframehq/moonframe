//! What live reload does with a change, as GPUI's watcher sorts it.

use {
    crate::{
        poll,
        tests::{FRAME, open, shows},
        watch::{Changed, changed, watching},
    },
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{Arc, mpsc},
        time::Duration,
    },
};

#[cfg(all(not(feature = "sealed"), any(target_os = "macos", target_os = "linux")))]
impl crate::watch::Watching {
    /// Waits for the wake a full reload comes with, then stops the watcher,
    /// so that the next frame shows it: a duplicate event holding the queue as
    /// the frame draws would put it off.
    pub(super) fn wait_and_stop<T>(&mut self, wakes: &mpsc::Receiver<T>) -> T {
        let wake = self.wait_for_full(wakes);
        self.stop();
        wake
    }

    /// The first notification may be for a different file, or a second
    /// event may hold the slot. Wait on actual wakes without advancing a
    /// frame. Keep the first timestamp for the latency measurements.
    pub(super) fn wait_for_full<T>(&self, wakes: &mpsc::Receiver<T>) -> T {
        use std::time::Instant;

        let deadline = Instant::now() + Duration::from_secs(5);
        let next = || {
            wakes
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("full component reload did not wake the test window")
        };
        let first = next();
        while !self.full_pending() {
            assert!(
                Instant::now() < deadline,
                "full component reload did not arrive"
            );
            next();
        }
        first
    }
}

#[test]
fn watched_shell_reuses_a_mod_that_manual_reload_reinitializes() {
    let project = tempfile::tempdir().unwrap();
    // FSEvents can report setup writes after the watch starts. Build the
    // initial tree under a different path so only the edit is in scope.
    let stage = project.path().join("stage");
    let module = stage.join("mods/counter");
    fs::create_dir_all(&module).unwrap();
    fs::write(
        module.join("main.luau"),
        r#"
        return mod {
            init = function(previous) return (previous or 0) + 1 end,
            view = function() return ui.text 'counter' end,
        }
    "#,
    )
    .unwrap();
    fs::write(
        stage.join("main.luau"),
        "return mod {view=function() return ui.text 'before' end}",
    )
    .unwrap();
    let app = project.path().join("app");
    fs::rename(stage, &app).unwrap();
    let mut window = open(&app);
    window.poll = Some(poll);
    let (post, wakes) = mpsc::channel();
    window.state.watching = Some(
        watching(
            &window.state,
            Arc::new(move || {
                let _ = post.send(());
            }),
        )
        .unwrap(),
    );
    let count = |ui: &crate::Ui| {
        let workspace = ui.workspace();
        let state = workspace.slot("counter").unwrap().state().unwrap().unwrap();
        state.as_i64().unwrap()
    };
    assert_eq!(count(&window.state), 1);
    assert!(shows(&window, "before"));
    let temp = project.path().join("new");
    fs::write(
        &temp,
        "return mod {view=function() return ui.text 'after' end}",
    )
    .unwrap();
    fs::rename(temp, app.join("main.luau")).unwrap();
    wakes.recv_timeout(Duration::from_secs(5)).unwrap();
    window.frame(FRAME);
    assert!(shows(&window, "after"));
    assert_eq!(count(&window.state), 1);
    window.state.workspace_mut().reload();
    assert_eq!(count(&window.state), 2);
}

#[test]
fn a_change_in_a_providers_folder_restarts_providers_and_any_other_reloads_mods() {
    let providers = [PathBuf::from("/app/providers")];
    let at = |path: &str| changed(Path::new(path), &providers);
    // A provider an agent adds: its script and manifest.
    assert_eq!(at("/app/providers/news/news.sh"), Some(Changed::Provider));
    assert_eq!(
        at("/app/providers/news/provider.toml"),
        Some(Changed::Provider)
    );
    // Its builds would loop back into a rebuild.
    assert_eq!(at("/app/providers/news/target/out.wasm"), None);
    assert_eq!(at("/app/providers/news/Cargo.lock"), None);
    // A mod's files, and its words.
    assert_eq!(at("/app/mods/news/main.luau"), Some(Changed::Module));
    assert_eq!(at("/app/style.luau"), Some(Changed::Module));
    assert_eq!(at("/app/locales/en.ftl"), Some(Changed::Module));
    // Neither: other files, and git's own.
    assert_eq!(at("/app/notes.txt"), None);
    assert_eq!(at("/app/.git/index.luau"), None);
}

#[cfg(all(not(feature = "sealed"), any(target_os = "macos", target_os = "linux")))]
#[test]
fn watcher_prepares_the_catalogue_and_rechecks_a_later_edit() {
    let project = tempfile::tempdir().unwrap();
    let stage = project.path().join("stage");
    let components = stage.join("components");
    fs::create_dir_all(&components).unwrap();
    let widget = |text: &str| {
        format!("return component {{title='{text}',build=function() return ui.text '{text}' end}}")
    };
    for index in 0..50 {
        fs::write(
            components.join(format!("widget{index}.luau")),
            widget("before"),
        )
        .unwrap();
    }
    fs::write(
        stage.join("main.luau"),
        "local show=use 'widget0' return mod {view=function() return show {} end}",
    )
    .unwrap();
    let app = project.path().join("app");
    fs::rename(stage, &app).unwrap();
    let mut window = open(&app);
    window.poll = Some(poll);
    assert!(shows(&window, "before"));
    let (post, wakes) = mpsc::channel();
    let watcher = watching(
        &window.state,
        Arc::new(move || {
            let _ = post.send(());
        }),
    )
    .unwrap();
    let file = app.join("components/widget0.luau");
    fs::write(&file, widget("middle")).unwrap();
    watcher.wait_for_full(&wakes);
    assert!(watcher.catalogue_pending());
    fs::write(&file, widget("after")).unwrap();
    window.state.watching = Some(watcher);
    window.frame(FRAME);
    assert_eq!(window.state.workspace().components()[0].title, "after");
    assert!(shows(&window, "after"));
}
