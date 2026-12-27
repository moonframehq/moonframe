#[path = "host_parity_gpui.rs"]
mod host_parity;
#[path = "relay_shared.rs"]
mod shared;

use {
    crate::{
        Moonframe,
        app::MainWindow,
        e2e::{Natives, Registry, Root, TestAppContext, Window, open_with_root},
        inspect::Pickable,
    },
    futures::StreamExt as _,
    gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels, Point, Render,
        Styled as _, canvas, div, point, px, size,
    },
    moonframe_core::{Data, Workspace},
    moonframe_providers::{Handle, Native, native::Factory, window_agent::WindowAgent},
    serde_json::Value,
    shared::{Case, GRANT, Host, Peer, WAIT, expected, feed},
    std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, mpsc},
        time::Instant,
    },
};

impl Host for Window<'_> {
    fn pick<R>(
        &mut self,
        (x, y): (f32, f32),
        visit: impl FnOnce(&Workspace, &moonframe_core::LayoutHit) -> R,
    ) -> R {
        let at = point(px(x), px(y));
        self.app.update(self.cx, |app, cx| {
            app.inspector.track_layout(true);
            assert!(app.inspector.layout_at(at, |_| ()).is_none());
            cx.notify();
        });
        self.settle();
        let result = self.cx.read_entity(&self.app, |app, _| {
            let inspector = &app.inspector;
            assert!(inspector.layout_at(point(px(-1.), px(y)), |_| ()).is_none());
            assert!(
                inspector
                    .layout_at(point(px(20.), px(20.)), |_| ())
                    .is_none()
            );
            eprintln!(
                "visible_hit,GPUI,draw={},point=({x},{y}),miss_rejected=true",
                inspector.frame()
            );
            inspector
                .layout_at(at, |hit| visit(&app.workspace, hit))
                .expect("visible private layout")
        });
        self.app.update(self.cx, |app, cx| {
            app.inspector.track_layout(false);
            assert!(app.inspector.layout_at(at, |_| ()).is_none());
            cx.notify();
        });
        self.settle();
        self.read(|ws| assert!(!ws.has_outgoing()));
        result
    }

    fn read<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        self.cx
            .read_entity(&self.app, |app, _| read(&app.workspace))
    }
}

// Count actual GPUI paints even when the inspector is completely off.
struct Observed(Entity<MainWindow>, Rc<Cell<u64>>);
impl Render for Observed {
    fn render(&mut self, _: &mut gpui_kit::Window, _: &mut Context<Self>) -> impl IntoElement {
        let count = self.1.clone();
        div().size_full().child(self.0.clone()).child(
            canvas(|_, _, _| (), move |_, (), _, _| count.set(count.get() + 1))
                .absolute()
                .size_full(),
        )
    }
}

type Request = (String, String, Data);
struct Delivery(mpsc::Sender<Request>);

fn relay() -> (Natives, mpsc::Receiver<Request>) {
    let (send, requests) = mpsc::channel();
    let factory: Factory = Arc::new(move || Box::new(Delivery(send.clone())));
    ([("relay".into(), factory)].into(), requests)
}

impl Native for Delivery {
    fn start(&mut self, _: &Handle) -> Result<(), String> {
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, msg: Data) {
        self.0.send((host.name().into(), from.into(), msg)).unwrap();
    }
}

fn track(w: &mut Window<'_>, on: bool) {
    w.app.update(w.cx, |app, cx| {
        app.inspector.picking = on;
        cx.notify()
    });
    w.settle();
}

fn observe(
    w: &mut Window<'_>,
    case: Case,
    stage: &str,
    edited: bool,
    inert: bool,
) -> (Point<Pixels>, shared::Row) {
    track(w, true);
    let at = w.cx.update(|_, cx| {
        let app = w.app.read(cx);
        let sink = app.inspector.recorded();
        let nodes = sink.borrow();
        let rect = |text: &str| {
            let mut hits = nodes
                .iter()
                .filter(|n| matches!(&n.crumb.block, Some(Pickable::Text(t)) if t == text));
            let n = hits.next().unwrap();
            assert!(hits.next().is_none());
            assert_eq!(n.bounds, n.visible);
            let b = n.bounds;
            [
                f32::from(b.left()),
                f32::from(b.top()),
                f32::from(b.size.width),
                f32::from(b.size.height),
            ]
        };
        let name = rect("Bea");
        let row = case.observe(
            "GPUI",
            stage,
            name,
            rect("9:42"),
            edited,
            app.inspector.frame(),
        );
        (
            point(px(name[0] + name[2] / 2.), px(name[1] + name[3] / 2.)),
            row,
        )
    });
    track(w, false);
    w.cx.update(|win, _| {
        let tree: Value = serde_json::from_str(&win.debug_a11y_tree_json().unwrap()).unwrap();
        let roles: Vec<_> = tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|n| {
                let aria = &n["aria"];
                let role = aria["role"].as_str()?;
                let click = aria["on_action"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|v| v == "Click"));
                Some((role, aria["label"].as_str().unwrap_or_default(), click))
            })
            .collect();
        eprintln!("relay_ax,GPUI,{stage},{roles:?}");
        assert_eq!(roles.iter().any(|(_, _, click)| *click), !inert);
        assert_eq!(
            roles.contains(&("TextInput", "Search people or messages…", false)),
            !inert
        );
        assert_eq!(roles.contains(&("Button", "B Bea 9:42 Bye", true)), !inert);
    });
    at
}

fn preview(ws: Workspace, case: Case, undo: bool) -> shared::Row {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let mut w = open_with_root(
        &mut cx,
        ws,
        tempfile::tempdir().unwrap(),
        Registry::default(),
        Natives::default(),
        Root::new,
    );
    w.cx.simulate_resize(size(px(case.width as f32), px(600.)));
    w.cx.simulate_accessibility_activation();
    w.settle();
    let (pos, row) = observe(
        &mut w,
        case,
        if undo {
            "inverse"
        } else {
            "preview"
        },
        !undo,
        true,
    );
    w.click_at(pos);
    w.read(|ws| assert!(!ws.has_outgoing()));
    row
}

#[test]
fn clipped_and_stale_picks_are_rejected() {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dir = shared::project(260);
    let mut ws = crate::capabilities::open_for_window(dir.path(), false, None);
    feed(&mut ws, "", "fake");
    let (providers, requests) = relay();
    let mut w = open_with_root(&mut cx, ws, dir, Registry::default(), providers, Root::new);
    w.cx.update(|win, _| win.activate_window());
    w.cx.simulate_resize(size(px(800.), px(600.)));
    w.settle();
    let at = point(px(70.), px(210.));
    w.app.update(w.cx, |app, cx| {
        app.inspector.track_layout(true);
        cx.notify()
    });
    w.settle();
    w.cx.read_entity(&w.app, |app, _| {
        assert!(app.workspace.problems().is_empty());
        assert!(app.inspector.layout_at(at, |_| ()).is_some());
    });
    w.app.update(w.cx, |app, cx| {
        app.inspector
            .layout_at(at, |hit| shared::reorder(&mut app.workspace, hit))
            .unwrap();
        app.inspector.track_layout(false);
        app.inspector.track_layout(true);
        assert!(app.inspector.layout_at(at, |_| ()).is_none());
        cx.notify()
    });
    w.settle();
    w.cx.simulate_resize(size(px(800.), px(218.)));
    w.settle();
    w.app.update(w.cx, |app, cx| {
        let inspector = &mut app.inspector;
        assert!(
            inspector
                .recorded()
                .borrow()
                .iter()
                .any(|n| n.crumb.layout.is_some()
                    && n.visible.contains(&at)
                    && n.visible != n.bounds)
        );
        assert!(inspector.layout_at(at, |_| ()).is_none());
        cx.notify();
    });
    w.cx.simulate_resize(size(px(800.), px(600.)));
    w.settle();
    w.cx.read_entity(&w.app, |app, _| {
        assert!(app.inspector.layout_at(at, |_| ()).is_some())
    });
    assert!(requests.try_recv().is_err());
    eprintln!(
        "visible_controls,GPUI,wrong_owner=denied,copy=missing,reorder=stale,reenable=empty,clipped=rejected"
    );
}

fn run(case: Case) {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dir = shared::project(case.width);
    let mut ws = crate::capabilities::open_for_window(dir.path(), false, None);
    feed(&mut ws, "", "fake");
    let (providers, requests) = relay();
    let (agent, client) = WindowAgent::new(GRANT);
    let launch = Moonframe::new("relay").window_agent(agent);
    let paints = Rc::new(Cell::new(0));
    let mut w = open_with_root(
        &mut cx,
        ws,
        dir,
        Registry::default(),
        providers,
        |main, win, cx| {
            main.update(cx, |main, cx| {
                main.install_capture(launch.capture.unwrap(), cx)
            });
            let child = cx.new(|_| Observed(main, paints.clone()));
            Root::new(child, win, cx)
        },
    );
    // TestWindow starts inactive. GPUI omits inactive focus paths from
    // events, so moving the handle alone would never deliver input blur.
    w.cx.update(|win, _| win.activate_window());
    w.cx.simulate_resize(size(px(800.), px(600.)));
    w.cx.simulate_accessibility_activation();
    w.settle();
    let peer = Peer::start(client, || w.cx.run_until_parked());
    w.read(|ws| case.live(ws, false, false));
    let initial = paints.get();
    advance(&mut w);
    let untouched = paints.get() - initial;
    assert_eq!(untouched, 0);
    observe(&mut w, case, "initial", false, false);
    let header = w.bounds("rl-sidebar-head");
    let field = point(header.center().x, header.top() + px(54.));
    let mut focus = None;
    let refresh = |w: &mut Window<'_>, query: &str, selected: &str| {
        w.app.update(w.cx, |app, cx| {
            feed(&mut app.workspace, query, selected);
            cx.notify()
        });
        w.settle();
    };
    let mut next = Some(shared::initial_grant());
    for undo in [false, true] {
        #[cfg(feature = "capture")]
        let before_image = pixels(w._folder.path(), case, undo, undo);
        let root = w._folder.path().to_owned();
        let (patch, projected) = shared::review(&mut w, case, undo, next.take(), &root, |ws| {
            preview(ws, case, undo)
        });
        assert!(requests.try_recv().is_err());
        let before = paints.get();
        let written = shared::ReviewHost::publish(&mut w, &root, patch);
        assert!(paints.get() > before);
        w.read(|ws| case.live(ws, !undo, undo));
        let (_, actual) = observe(
            &mut w,
            case,
            if undo {
                "undo"
            } else {
                "apply"
            },
            !undo,
            false,
        );
        assert_eq!(projected, actual);
        next = written.loaded(&mut w);
        if !undo {
            w.read(|ws| shared::replay_loaded(ws, case));
        }
        assert_eq!(next.is_some(), !undo && case.width < 280);
        if case.width < 280 {
            eprintln!(
                "relay_client,GPUI,{},{},undo={undo},permission=none,queued=true,loaded=true",
                case.width, case.inspect
            );
        }
        #[cfg(feature = "capture")]
        if let Some(before) = before_image {
            let after = pixels(w._folder.path(), case, undo, !undo).unwrap();
            assert_eq!(before.dimensions(), after.dimensions());
            let changed = before
                .pixels()
                .zip(after.pixels())
                .filter(|(a, b)| a != b)
                .count();
            eprintln!(
                "relay_pixels,GPUI-replay,{},{},undo={undo},changed={changed}",
                case.width, case.inspect
            );
            assert_eq!(changed > 0, case.width < 280);
        }
        if undo {
            break;
        }
        w.app.update(w.cx, |app, _| {
            assert!(app.workspace.trace_view("sidebar", case.inspect))
        });
        w.click_at(field);
        let handle = w.cx.update(|win, cx| win.focused(cx).unwrap());
        let start = Instant::now();
        w.typed("b");
        assert_eq!(
            requests.recv_timeout(WAIT).unwrap(),
            expected("set_search", "query", "b")
        );
        refresh(&mut w, "b", "fake");
        w.cx.update(|win, _| assert!(handle.is_focused(win)));
        w.click("conversation-list-row");
        assert_eq!(
            requests.recv_timeout(WAIT).unwrap(),
            expected("select_chat", "id", "b")
        );
        refresh(&mut w, "b", "b");
        eprintln!(
            "relay_input,GPUI,{},{},settled_us={}",
            case.width,
            case.inspect,
            start.elapsed().as_micros()
        );
        w.read(|ws| {
            assert_eq!(
                ws.slot("sidebar").unwrap().view_history().next().is_some(),
                case.inspect
            );
            case.live(ws, true, true);
        });
        observe(&mut w, case, "work", true, false);
        w.click_at(field);
        focus = Some(w.cx.update(|win, cx| win.focused(cx).unwrap()));
    }
    let search = focus.unwrap();
    w.cx.update(|win, _| assert!(search.is_focused(win)));
    shared::restored(w._folder.path());
    w.keys("backspace");
    assert_eq!(
        requests.recv_timeout(WAIT).unwrap(),
        expected("set_search", "query", "")
    );
    refresh(&mut w, "", "b");
    let lost = Rc::new(Cell::new(0));
    let _subscription = w.cx.update(|win, cx| {
        assert!(win.is_window_active());
        assert!(search.is_focused(win));
        let lost = lost.clone();
        win.on_focus_out(&search, cx, move |_, _, _| lost.set(lost.get() + 1))
    });
    // Preserve both seconds so an extra paint can be located within a blink cycle.
    let mut counts = [0; 16];
    for count in &mut counts {
        let before = paints.get();
        w.cx.executor()
            .advance_clock(std::time::Duration::from_millis(125));
        w.cx.run_until_parked();
        *count = paints.get() - before;
    }
    eprintln!(
        "visible_caret,GPUI,{},{},ticks={counts:?}",
        case.width, case.inspect
    );
    assert_eq!(counts[..8].iter().sum::<u64>(), 2, "first focused second");
    assert_eq!(&counts[8..12], &counts[12..], "caret cadence changed");
    let caret: u64 = counts[8..].iter().sum();
    assert_eq!(caret, 2, "the default focused caret blinks every 500 ms");
    w.click_at(point(px(700.), px(500.)));
    w.cx.update(|win, cx| win.blur(cx));
    w.app.update(w.cx, |app, _| {
        assert!(app.workspace.trace_view("sidebar", case.inspect))
    });

    w.settle();
    w.cx.update(|win, _| {
        assert!(win.is_window_active());
        assert!(!search.is_focused(win));
    });
    assert_eq!(lost.get(), 1, "search must receive focus-out");
    let frames = paints.get();
    let builds = w.read(Workspace::views_run);
    advance(&mut w);
    let blur = paints.get() - frames;
    advance(&mut w);
    eprintln!(
        "relay_motion,GPUI,{},{},active=true,focus_out={},untouched={untouched},focused={caret},after_blur={blur},second_interval={}",
        case.width,
        case.inspect,
        lost.get(),
        paints.get() - frames - blur
    );
    assert_eq!(paints.get(), frames, "blurred search kept repainting");
    assert_eq!(w.read(Workspace::views_run), builds);
    peer.finish();
    eprintln!(
        "relay_idle,GPUI,{},{},default_cursor,drains=16,draws=0,views=0",
        case.width, case.inspect
    );
}

fn advance(w: &mut Window<'_>) {
    for _ in 0..8 {
        w.cx.executor()
            .advance_clock(std::time::Duration::from_millis(125));
        w.cx.run_until_parked();
    }
}

#[test]
fn relay_workload() {
    for width in [260, 280, 320] {
        for inspect in [false, true] {
            // Each TestAppContext reuses the first window ID. Isolate its
            // thread-local stack measurement cache from the previous case.
            std::thread::spawn(move || run(Case { width, inspect }))
                .join()
                .unwrap();
        }
    }
}

// TestAppContext has no GPU. A separate offscreen render reads the same
// published component bytes and the same synthetic data, without a watcher.
#[cfg(feature = "capture")]
fn pixels(
    root: &std::path::Path,
    case: Case,
    filtered: bool,
    edited: bool,
) -> Option<image::RgbaImage> {
    use {
        crate::{
            app::{Hub, Launch, MoonframeApp},
            backends::Backends,
        },
        gpui_kit::HeadlessAppContext,
        moonframe_packages::paths::Folders,
    };
    std::env::var_os("MOONFRAME_RELAY_PIXELS")?;
    let root = root.to_owned();
    Some(
        std::thread::spawn(move || {
            let mut cx = HeadlessAppContext::with_platform(
                crate::render_entry::window::text_system(),
                Arc::new(crate::assets::Assets::new(None)),
                gpui_platform_capture::current_headless_renderer,
            );
            let mut ws = crate::capabilities::open_for_window(root.as_path(), false, None);
            if filtered {
                feed(&mut ws, "b", "b");
            } else {
                feed(&mut ws, "", "fake");
            }
            let chrome = ws.chrome();
            let folders = Folders {
                builtin: root,
                host: None,
                user: None,
                profile: None,
                bundled: None,
            };
            let backends = Arc::new(Backends::for_app("relay"));
            let views = Registry::default();
            let (providers, _requests) = relay();
            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::actions::bind_keys(cx);
                Hub::install(
                    &ws,
                    providers,
                    Launch {
                        view_diagnostics: None,
                        entries: Default::default(),
                        providers: Default::default(),
                        folders: folders.clone(),
                        backends: backends.clone(),
                        views: views.clone(),
                        chrome,
                        windows: Default::default(),
                    },
                    cx,
                );
            });
            let mut entity = None;
            let handle = cx
                .open_window(size(px(800.), px(600.)), |win, cx| {
                    let app = cx
                        .new(|cx| MoonframeApp::new(ws, chrome, folders, backends, views, win, cx));
                    entity = Some(app.clone());
                    let main = cx.new(|cx| MainWindow::new(app, None, win, cx));
                    cx.new(|cx| Root::new(main, win, cx))
                })
                .unwrap();
            for _ in 0..4 {
                cx.run_until_parked();
                cx.update_window(handle.into(), |_, win, cx| {
                    win.simulate_next_frame(cx);
                    win.refresh();
                    win.draw(cx).clear(cx);
                })
                .unwrap();
            }
            let image = cx.capture_screenshot(handle.into()).unwrap();
            cx.read_entity(&entity.unwrap(), |app, _| {
                case.live(&app.workspace, edited, filtered)
            });
            image
        })
        .join()
        .unwrap(),
    )
}

impl shared::ReviewHost for Window<'_> {
    fn rendered(&mut self, edited: bool) -> shared::MountedRows {
        track(self, true);
        let result = self.cx.read_entity(&self.app, |app, _| {
            let sink = app.inspector.recorded();
            let nodes = sink.borrow();
            shared::mounted_rows("GPUI", app.inspector.frame(), edited, |text| {
                nodes
                    .iter()
                    .filter(|n| matches!(&n.crumb.block, Some(Pickable::Text(t)) if t == text))
                    .map(|n| {
                        assert_eq!(n.bounds, n.visible);
                        let b = n.bounds;
                        [
                            b.left().into(),
                            b.top().into(),
                            b.size.width.into(),
                            b.size.height.into(),
                        ]
                    })
                    .collect()
            })
        });
        track(self, false);
        result
    }

    fn update_peer(&mut self, change: impl FnOnce(&mut Workspace)) {
        // Deliver the peer update between the review draw and approval.
        // A full window refresh can also remeasure the picked owner.
        self.app
            .update(self.cx, |app, _| change(&mut app.workspace));
    }

    fn publish(&mut self, root: &std::path::Path, patch: shared::Approved) -> shared::Written {
        let w = self;
        let path = root.join(shared::FILE);
        let (events, mut reports) = w.app.update(w.cx, |app, cx| {
            app.watch_source_reload(path.clone(), cx).unwrap()
        });
        let written = patch.write(root);
        let until = Instant::now() + WAIT;
        while events
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .unwrap()
            != path
        {}
        let foreground = w.cx.foreground_executor().clone();
        assert_eq!(
            foreground.block_test(reports.next()).unwrap().4,
            moonframe_core::ShellReload::Full
        );
        // One write is several OS events, and the last can come after the
        // reload. Heard later, it would paint while the caret is counted.
        w.app.update(w.cx, |app, _| app.stop_watching());
        advance(w);
        w.settle();
        written
    }

    fn decide(review: Data, accept: bool) -> bool {
        let mut cx = TestAppContext::single();
        cx.executor().allow_parking();
        let dir = shared::transfer::dialog();
        let mut ws = Workspace::open(dir.path(), false);
        ws.set_host("review", review.clone());
        let mut w = open_with_root(
            &mut cx,
            ws,
            dir,
            Registry::default(),
            Natives::default(),
            Root::new,
        );
        w.cx.update(|win, _| win.activate_window());
        w.cx.simulate_resize(size(px(800.), px(600.)));
        track(&mut w, true);
        w.cx.read_entity(&w.app, |app, _| {
            let sink = app.inspector.recorded();
            let nodes = sink.borrow();
            shared::transfer::verify_summary(&review, |label| {
                nodes
                    .iter()
                    .filter(|n| {
                        matches!(&n.crumb.block, Some(Pickable::Text(t)) if t == label)
                            && n.bounds == n.visible
                            && n.visible.size.width > px(0.)
                    })
                    .map(|n| f32::from(n.bounds.center().y))
                    .collect()
            });
        });
        track(&mut w, false);
        w.keys(if !accept {
            "escape"
        } else if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        });
        w.read(shared::transfer::decision)
    }
}

#[test]
fn private_layout_transfer() {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dir = shared::project(260);
    let root = dir.path().to_owned();
    shared::transfer::mount(&root);
    let mut ws = crate::capabilities::open_for_window(root.as_path(), false, None);
    feed(&mut ws, "", "fake");
    let (providers, requests) = relay();
    let mut w = open_with_root(&mut cx, ws, dir, Registry::default(), providers, Root::new);
    w.cx.update(|win, _| win.activate_window());
    w.cx.simulate_resize(size(px(1000.), px(600.)));
    w.settle();
    shared::transfer_review(&mut w, &root, preview);
    assert!(requests.try_recv().is_err());
}

impl shared::explorer::ExplorerHost for Window<'_> {
    fn read<R>(&mut self, f: impl FnOnce(&Workspace) -> R) -> R {
        self.cx.read_entity(&self.app, |app, _| f(&app.workspace))
    }

    fn mutate(&mut self, f: impl FnOnce(&mut Workspace)) {
        self.app.update(self.cx, |app, cx| {
            f(&mut app.workspace);
            cx.notify();
        });
        self.settle();
    }

    fn publish(
        &mut self,
        root: &std::path::Path,
        approved: moonframe_providers::window_agent::review::ApprovedReview,
    ) {
        let path = root.join(shared::explorer::FILE);
        let (events, mut reports) = self.app.update(self.cx, |app, cx| {
            app.watch_source_reload(path.clone(), cx).unwrap()
        });
        shared::explorer::publish_approved(root, approved);
        let until = Instant::now() + WAIT;
        while events
            .recv_timeout(until.saturating_duration_since(Instant::now()))
            .unwrap()
            != path
        {}
        let foreground = self.cx.foreground_executor().clone();
        assert_eq!(
            foreground.block_test(reports.next()).unwrap().4,
            moonframe_core::ShellReload::Full
        );
        self.cx.run_until_parked();
        self.settle();
    }

    fn decide(review: Data, accept: bool) -> bool {
        <Self as shared::ReviewHost>::decide(review, accept)
    }

    fn detail_visible(&mut self, label: &str) -> bool {
        track(self, true);
        let visible = self.cx.read_entity(&self.app, |app, _| {
            app.inspector.recorded().borrow().iter().any(|n| {
                n.bounds.left() < px(239.)
                    && n.bounds == n.visible
                    && matches!(&n.crumb.block, Some(Pickable::Text(t)) if t == label)
            })
        });
        track(self, false);
        visible
    }
}

#[test]
fn reusable_explorer_threshold_review() {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dir = shared::explorer::project();
    let root = dir.path().to_owned();
    let mut ws = crate::capabilities::open_for_window(root.as_path(), false, None);
    shared::explorer::feed(&mut ws);
    let mut w = open_with_root(
        &mut cx,
        ws,
        dir,
        Registry::default(),
        Natives::default(),
        Root::new,
    );
    w.cx.update(|win, _| win.activate_window());
    w.cx.simulate_resize(size(px(800.), px(600.)));
    w.settle();
    shared::explorer::run_reusable_review(&mut w, &root);
}
