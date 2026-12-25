//! Real file worker and filesystem watcher. Only the headless driver waits
//! for callbacks. A watcher wake gets one frame to show the new shell.
use {
    crate::{
        Ui,
        tests::{
            FRAME,
            save::{
                DEVTOOLS_SOURCE, Drain, FIRST, NEXT, ORIGINAL, deliver, editor, focus,
                open_project, replace, shortcut,
            },
            settle, shows,
        },
        watch,
    },
    moonframe_core::{DEVTOOLS, Data},
    rune::Runtime,
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
    tempfile::TempDir,
};

const TIMEOUT: Duration = Duration::from_secs(5);

struct Project {
    main: Runtime<Ui>,
    side: Runtime<Ui>,
    files: mpsc::Receiver<(Instant, Drain)>,
    project: TempDir,
    _toolbox: TempDir,
}

pub(super) fn toolbox() -> TempDir {
    // Both watched layers are private. An edit in the checkout cannot
    // wake this test or change the toolbox while a save is in flight.
    let toolbox = tempfile::tempdir().unwrap();
    let tools = toolbox.path().join("mods/devtools");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("main.luau"), DEVTOOLS_SOURCE).unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    fs::copy(app.join("style.luau"), toolbox.path().join("style.luau")).unwrap();
    let components = toolbox.path().join("components");
    fs::create_dir(&components).unwrap();
    for file in fs::read_dir(app.join("components")).unwrap() {
        let file = file.unwrap();
        if file.path().extension().is_some_and(|ext| ext == "luau") {
            fs::copy(file.path(), components.join(file.file_name())).unwrap();
        }
    }
    toolbox
}

impl Project {
    fn edited() -> Self {
        let toolbox = toolbox();
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("main.luau"), ORIGINAL).unwrap();
        let (post, files) = mpsc::channel();
        let (mut main, mut side) = open_project(&project, toolbox.path(), move |done| {
            post.send((Instant::now(), done)).unwrap();
        });
        let (_, read) = files.recv_timeout(TIMEOUT).unwrap();
        deliver(&mut main, &mut side, read);
        editor(&side, ORIGINAL);
        focus(&mut side);
        replace(&mut side, FIRST);
        Self {
            main,
            side,
            files,
            project,
            _toolbox: toolbox,
        }
    }

    fn watch(&mut self) -> mpsc::Receiver<Instant> {
        let (post, wakes) = mpsc::channel();
        self.main.state.watching = Some(
            watch::watching(
                &self.main.state,
                Arc::new(move || {
                    // Duplicate notifications can outlive the receiver.
                    let _ = post.send(Instant::now());
                }),
            )
            .unwrap(),
        );
        wakes
    }

    /// Waits for the wake that brings `FIRST`, and returns when it came.
    fn woken(&self, wakes: &mpsc::Receiver<Instant>) -> Instant {
        let deadline = Instant::now() + TIMEOUT;
        let watching = self.main.state.watching.as_ref().unwrap();
        loop {
            let wake = wakes
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the save did not wake the window");
            if watching.source_pending(FIRST) {
                return wake;
            }
        }
    }

    fn source(&self) -> Data {
        self.main
            .state
            .workspace()
            .slot(DEVTOOLS)
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .get("source")
            .unwrap()
            .clone()
    }

    fn save(&mut self) -> Instant {
        let key = shortcut('s');
        let start = Instant::now();
        self.side.key(key);
        self.side.frame(FRAME);
        self.main.frame(FRAME);
        assert!(shows(&self.main, "private original"));
        start
    }

    fn saved(&self, draft: &str) {
        let file = self.source();
        assert!(file.get("ticket").is_none() && file.get("saving").is_none());
        assert_eq!(file.get("status").and_then(Data::as_str), Some("Saved"));
        assert_eq!(file.get("loaded").and_then(Data::as_str), Some(FIRST));
        assert_eq!(file.get("text").and_then(Data::as_str), Some(draft));
        assert_eq!(
            file.get("dirty").and_then(Data::as_bool),
            Some(draft != FIRST)
        );
    }

    fn first_frame(&mut self) -> (Instant, Instant) {
        self.main.state.watching.as_mut().unwrap().stop();
        let before = self.main.stats.commits;
        let began = Instant::now();
        self.main.frame(FRAME);
        let end = Instant::now();
        assert_eq!(self.main.stats.commits, before + 1);
        assert!(!shows(&self.main, "private original"));
        assert!(self.main.elements().iter().any(|element| {
            element.text.as_deref() == Some("private first")
                && element.opacity > 0.
                && element.visible[2] > 0.
                && element.visible[3] > 0.
        }));
        (began, end)
    }
}

#[test]
fn saved_shell_appears_on_the_first_watcher_frame() {
    let mut app = Project::edited();
    let wakes = app.watch();
    let start = app.save();
    let (posted, receipt) = app.files.recv_timeout(TIMEOUT).unwrap();
    assert!(app.main.update_if(receipt));
    let accepted = Instant::now();
    app.saved(FIRST);
    assert!(shows(&app.main, "private original"));
    let wake = app.woken(&wakes);
    assert!(wake >= start);
    let (began, end) = app.first_frame();
    assert_eq!(
        fs::read(app.project.path().join("main.luau")).unwrap(),
        FIRST.as_bytes()
    );
    app.saved(FIRST);
    settle(&mut app.side);
    editor(&app.side, FIRST);
    assert!(shows(&app.side, "Saved"));
    let ns = |time: Instant| time.duration_since(start).as_nanos();
    println!(
        "save_reload_ns,{},{},{},{},{}",
        ns(posted),
        ns(accepted),
        ns(wake),
        ns(began),
        ns(end)
    );
}

#[test]
#[ignore = "wall times for fresh Rune projects, see plans/reload-rune.md"]
fn measure_watched_saves() {
    for _ in 0..8 {
        saved_shell_appears_on_the_first_watcher_frame();
    }
}

#[test]
fn reload_before_receipt_preserves_the_next_draft() {
    let mut app = Project::edited();
    let wakes = app.watch();
    app.save();
    let (_, receipt) = app.files.recv_timeout(TIMEOUT).unwrap();
    replace(&mut app.side, NEXT);
    let pending = app.source();
    assert_eq!(pending.get("saving").and_then(Data::as_str), Some(FIRST));
    assert_eq!(pending.get("loaded").and_then(Data::as_str), Some(ORIGINAL));
    assert_eq!(pending.get("text").and_then(Data::as_str), Some(NEXT));
    app.woken(&wakes);
    app.first_frame();
    assert_eq!(app.source(), pending);
    settle(&mut app.side);
    editor(&app.side, NEXT);
    deliver(&mut app.main, &mut app.side, receipt);
    app.saved(NEXT);
    editor(&app.side, NEXT);
    assert!(shows(&app.side, "● Unsaved"));
    assert_eq!(
        fs::read(app.project.path().join("main.luau")).unwrap(),
        FIRST.as_bytes()
    );
}

#[test]
fn replacement_at_reload_cannot_receive_the_completed_save() {
    let mut app = Project::edited();
    // Register an existing directory even on non-recursive OS backends.
    let replacement = app.project.path().join("mods/devtools/main.luau");
    fs::create_dir_all(replacement.parent().unwrap()).unwrap();
    let wakes = app.watch();
    app.save();
    let (_, receipt) = app.files.recv_timeout(TIMEOUT).unwrap();
    wakes.recv_timeout(TIMEOUT).unwrap();
    // After the save has woken the host but before it runs the frame, a
    // higher layer shadows the editor with the same code at another path.
    fs::write(&replacement, DEVTOOLS_SOURCE).unwrap();
    // A duplicate shell wake does not prove the watcher saw the editor.
    let deadline = Instant::now() + TIMEOUT;
    let watching = app.main.state.watching.as_ref().unwrap();
    while !watching.full_pending() {
        wakes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
    app.first_frame();
    assert_eq!(
        app.main.state.workspace().slot(DEVTOOLS).unwrap().source(),
        Some(replacement.as_path())
    );
    assert!(!app.main.update_if(receipt));
    assert!(app.main.state.source_access.is_none());
    assert_eq!(
        fs::read(app.project.path().join("main.luau")).unwrap(),
        FIRST.as_bytes()
    );
}

#[test]
fn failed_rename_keeps_the_draft_and_allows_retry() {
    let mut app = Project::edited();
    let file = app.project.path().join("main.luau");
    let backup = app.project.path().join("original");
    fs::rename(&file, &backup).unwrap();
    fs::create_dir(&file).unwrap();
    app.save();
    let (_, failed) = app.files.recv_timeout(TIMEOUT).unwrap();
    deliver(&mut app.main, &mut app.side, failed);
    let source = app.source();
    assert!(source.get("ticket").is_none() && source.get("saving").is_none());
    assert_eq!(source.get("loaded").and_then(Data::as_str), Some(ORIGINAL));
    assert_eq!(source.get("dirty").and_then(Data::as_bool), Some(true));
    let error = source.get("error").and_then(Data::as_str).unwrap();
    assert!(!error.is_empty() && shows(&app.side, error));
    editor(&app.side, FIRST);
    assert!(file.is_dir());
    assert_eq!(fs::read(&backup).unwrap(), ORIGINAL.as_bytes());

    fs::remove_dir(&file).unwrap();
    fs::rename(backup, &file).unwrap();
    let wakes = app.watch();
    app.save();
    let (_, receipt) = app.files.recv_timeout(TIMEOUT).unwrap();
    app.woken(&wakes);
    app.first_frame();
    deliver(&mut app.main, &mut app.side, receipt);
    app.saved(FIRST);
    assert_eq!(fs::read(file).unwrap(), FIRST.as_bytes());
}
