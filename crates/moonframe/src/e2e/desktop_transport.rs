//! End-to-end GPUI test of detachable playback controls across the real main
//! window and a real detached `ModWindow`: verifies two-view pause/seek sync,
//! no focus theft on transport updates, and automatic unmount on window close
//! while playback continues uninterrupted.

use {
    super::*,
    gpui_kit::AnyWindowHandle,
    moonframe_core::{Action, Data, TextOf},
    moonframe_providers::{
        ProviderOptions,
        desktop::{
            DesktopError as Error, DesktopHost, DesktopState as State, PlaybackControl,
            PlaybackStatus, Selection,
        },
        from_json,
    },
    serde_json::json,
    std::{
        sync::{
            Arc, Condvar, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

const TOTAL: u64 = 144_000;
const RATE: u32 = 48_000;

struct FakeStream {
    playing: bool,
    position: u64,
    cancelled: bool,
    changed: bool,
}

struct FakeRuntime {
    inner: Mutex<FakeStream>,
    wake: Condvar,
}

struct FakeControl(Arc<FakeRuntime>);

impl PlaybackControl for FakeControl {
    fn pause(&self) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        s.playing = false;
        s.changed = true;
        self.0.wake.notify_all();
        Ok(())
    }

    fn resume(&self) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        s.playing = true;
        s.changed = true;
        self.0.wake.notify_all();
        Ok(())
    }

    fn seek(&self, frame: u64) -> Result<(), Error> {
        let mut s = self.0.inner.lock().unwrap();
        s.position = frame.min(TOTAL);
        s.changed = true;
        self.0.wake.notify_all();
        Ok(())
    }

    fn cancel(&self) {
        let mut s = self.0.inner.lock().unwrap();
        s.cancelled = true;
        s.playing = false;
        self.0.wake.notify_all();
    }
}

fn controlled_play(
    _bytes: &[u8],
    _op: &str,
    stop: &AtomicBool,
    on_start: &dyn Fn(Arc<dyn PlaybackControl>),
    on_status: &dyn Fn(PlaybackStatus),
) -> Result<State, Error> {
    let rt = Arc::new(FakeRuntime {
        inner: Mutex::new(FakeStream {
            playing: true,
            position: 12_000,
            cancelled: false,
            changed: false,
        }),
        wake: Condvar::new(),
    });
    on_start(Arc::new(FakeControl(rt.clone())));
    on_status(PlaybackStatus {
        playing: true,
        position: 12_000,
        total: TOTAL,
        sample_rate: RATE,
    });
    let mut guard = rt.inner.lock().unwrap();
    loop {
        if guard.cancelled || stop.load(Ordering::Acquire) {
            return Ok(State::Cancelled);
        }
        if guard.changed {
            guard.changed = false;
            let status = PlaybackStatus {
                playing: guard.playing,
                position: guard.position,
                total: TOTAL,
                sample_rate: RATE,
            };
            drop(guard);
            on_status(status);
            guard = rt.inner.lock().unwrap();
            continue;
        }
        let (next, _) = rt
            .wake
            .wait_timeout(guard, Duration::from_millis(15))
            .unwrap();
        guard = next;
    }
}

fn fake_capture(_: &Workspace, _: &str, _: &str) -> Result<Selection, Error> {
    Ok(Selection {
        revision: 42,
        read: Box::new(|_| Ok(vec![0u8; 64])),
    })
}

fn settle_mod(pane: &mut VisualTestContext) {
    for _ in 0..4 {
        pane.run_until_parked();
        pane.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.refresh();
        });
        pane.run_until_parked();
    }
}

fn wait_for(window: &mut Window<'_>, label: &str, mut pred: impl FnMut(&Workspace) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // Fires the timer a delivery past its budget resumes on.
        window.cx.executor().advance_clock(Duration::from_millis(2));
        window.settle();
        let ok = window
            .app
            .read_with(window.cx, |app, _| pred(&app.workspace));
        if ok {
            return;
        }
        if Instant::now() >= deadline {
            window.app.read_with(window.cx, |app, _| {
                let ws = &app.workspace;
                panic!(
                    "timed out waiting for {label}: has_browser={} browser_err={:?} playback={:?} playing={:?} browser_t={:?} transport_t={:?} problems={:?}",
                    ws.slot("browser").is_some(),
                    ws.slot("browser").and_then(|s| s.error()),
                    ws.slot("browser").and_then(|s| s.state_field("playback")),
                    ws.slot("browser").and_then(|s| s.state_field("playing")),
                    ws.slot("browser").and_then(|s| s.state_field("transport")),
                    ws.slot("transport").and_then(|s| s.state_field("transport")),
                    ws.problems(),
                );
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn gpui_cabinet_and_detached_mod_window_share_transport_without_focus_theft(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let player = Workspace::open(root.join("examples/player"), false);
    assert!(player.problems().is_empty(), "{:?}", player.problems());

    let dir = tempfile::tempdir().unwrap();
    let cabinet = root.join("examples/cabinet");
    let app_dir = root.join("app");
    std::os::unix::fs::symlink(cabinet.join("main.luau"), dir.path().join("main.luau")).unwrap();
    std::os::unix::fs::symlink(cabinet.join("style.luau"), dir.path().join("style.luau")).unwrap();
    std::os::unix::fs::symlink(cabinet.join("mods"), dir.path().join("mods")).unwrap();
    let comps = dir.path().join("components");
    std::fs::create_dir_all(&comps).unwrap();
    for src in [app_dir.join("components"), cabinet.join("components")] {
        for entry in std::fs::read_dir(src).unwrap() {
            let entry = entry.unwrap();
            let dest = comps.join(entry.file_name());
            let _ = std::fs::remove_file(&dest);
            if entry.path().is_file() {
                std::os::unix::fs::symlink(entry.path(), dest).unwrap();
            }
        }
    }
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );

    let host = DesktopHost::player(
        &player,
        "browser",
        fake_capture,
        |_, _, _, _| unreachable!(),
    )
    .unwrap()
    .with_controlled_play(controlled_play);

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
    });
    let chrome = workspace.chrome();
    let views = Registry::default();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: None,
        profile: None,
        bundled: None,
    };
    let backends = Arc::new(Backends::for_app("e2e-desktop-transport"));
    cx.update(|cx| {
        Hub::install(
            &workspace,
            Natives::default(),
            Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: ProviderOptions {
                    desktop: Some(host),
                    ..ProviderOptions::default()
                },
                folders: folders.clone(),
                backends: backends.clone(),
                views: views.clone(),
                chrome,
                windows: Default::default(),
            },
            cx,
        );
    });
    let shutdown = TestAppShutdown(cx.clone());
    let mut app = None;
    let (_, visual) = cx.add_window_view(|window, cx| {
        let view =
            cx.new(|cx| MoonframeApp::new(workspace, chrome, folders, backends, views, window, cx));
        app = Some(view.clone());
        let main = cx.new(|cx| crate::app::MainWindow::new(view, None, window, cx));
        Root::new(main, window, cx)
    });
    let mut window = Window {
        cx: visual,
        app: app.unwrap(),
        _shutdown: shutdown,
        _folder: dir,
    };
    window.settle();
    let fs = from_json(&json!({
        "path": "/samples",
        "home": "/samples",
        "directories": {
            "/samples": {
                "revision": 42,
                "total": 1,
                "entries": [
                    { "name": "Pacific.wav", "path": "/samples/Pacific.wav", "id": "abc", "dir": false }
                ]
            }
        }
    }))
    .unwrap();
    let app_ref = window.app.clone();
    app_ref.update(window.cx, |app, cx| {
        app.workspace.set_host("fs", fs);
        app.deliver(
            "browser",
            Data::map([
                ("pick", Data::from("/samples/Pacific.wav")),
                ("index", Data::Integer(1)),
            ]),
            cx,
        );
    });
    window.settle();
    let main_handle: AnyWindowHandle = window.cx.update(|window, _| window.window_handle());

    let dispatch = |window: &mut Window<'_>, owner: &str, msg: Data| {
        let app_ref = window.app.clone();
        let owner = owner.to_owned();
        window.cx.update(|win, cx| {
            app_ref.update(cx, |app, cx| {
                app.dispatch(&owner, &Action::Send { to: None, msg }, win, cx);
            });
        });
    };

    // Start playback from Cabinet browser.
    dispatch(
        &mut window,
        "browser",
        Data::map([
            ("action", "desktop.play".into()),
            ("id", "selection".into()),
        ]),
    );
    wait_for(&mut window, "browser playing", |ws| {
        ws.slot("browser")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("state").cloned())
            == Some(Data::from("playing"))
    });

    // Detach into real GPUI ModWindow `transport`.
    dispatch(
        &mut window,
        "browser",
        Data::map([("action", "desktop.detach".into())]),
    );
    wait_for(&mut window, "transport mounted playing", |ws| {
        ws.slot("transport")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("state").cloned())
            == Some(Data::from("playing"))
    });
    let mod_handle = window
        .cx
        .update(|_, cx| cx.windows())
        .into_iter()
        .find(|h| *h != main_handle)
        .expect("detached transport ModWindow must be open");
    let mut detached = VisualTestContext::from_window(mod_handle, window.cx);
    settle_mod(&mut detached);

    // Keep a real composition open in Cabinet through the detached
    // controls' replies and the removal of the second window.
    dispatch(&mut window, "shell", "open-search".into());
    let search = desktop_input::Composition::begin(&mut window, "cabinet-filter", "Search");

    // Pause from detached ModWindow -> both windows agree on Paused.
    dispatch(
        &mut window,
        "transport",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "pause".into()),
        ]),
    );
    wait_for(&mut window, "both paused", |ws| {
        ws.slot("browser")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("state").cloned())
            == Some(Data::from("paused"))
            && ws
                .slot("transport")
                .and_then(|s| s.state_field("transport"))
                .and_then(|t| t.get("state").cloned())
                == Some(Data::from("paused"))
    });

    search.check(&mut window);

    // Seek to 72,000 from main window -> both views display 0:01.5 / 0:03.0.
    dispatch(
        &mut window,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "seek".into()),
            ("value", Data::Integer(72_000)),
            ("phase", "up".into()),
        ]),
    );
    wait_for(&mut window, "both sought 72000", |ws| {
        ws.slot("browser")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("position").cloned())
            == Some(Data::Integer(72_000))
            && ws
                .slot("transport")
                .and_then(|s| s.state_field("transport"))
                .and_then(|t| t.get("position").cloned())
                == Some(Data::Integer(72_000))
    });
    let (browser_text, transport_text) = window.app.read_with(window.cx, |app, _| {
        (
            app.workspace
                .drawn_text(&TextOf::Mod("browser".into()))
                .unwrap(),
            app.workspace
                .drawn_text(&TextOf::Mod("transport".into()))
                .unwrap(),
        )
    });
    assert!(browser_text.contains("0:01.5 / 0:03.0"), "{browser_text}");
    assert!(
        transport_text.contains("0:01.5 / 0:03.0"),
        "{transport_text}"
    );

    search.check(&mut window);

    // Close detached ModWindow -> unmounts `transport` cleanly while playback continues in main window.
    detached.update(|w, _| w.remove_window());
    window.settle();
    assert_eq!(window.cx.update(|_, cx| cx.windows().len()), 1);

    search.check(&mut window);

    // Resume from main window still works after detached ModWindow closed.
    dispatch(
        &mut window,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "resume".into()),
        ]),
    );
    wait_for(&mut window, "browser resumed", |ws| {
        ws.slot("browser")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("state").cloned())
            == Some(Data::from("playing"))
    });

    search.commit(&mut window);
    assert_eq!(
        window.app.read_with(window.cx, |app, _| {
            app.workspace.slot("shell").unwrap().state_field("query")
        }),
        Some(Data::from("🎵仮名xb"))
    );

    // Stop cleanly before test exits.
    dispatch(
        &mut window,
        "browser",
        Data::map([
            ("action", "desktop.transport".into()),
            ("command", "stop".into()),
        ]),
    );
    wait_for(&mut window, "browser cancelled", |ws| {
        ws.slot("browser")
            .and_then(|s| s.state_field("transport"))
            .and_then(|t| t.get("state").cloned())
            == Some(Data::from("cancelled"))
    });
}
