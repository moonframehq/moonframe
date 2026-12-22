//! Exercise the real Studio provider, the app window and GPU readback.
//! Uses the same example modules as the interactive and Rune launches.
#![allow(clippy::expect_used, clippy::unwrap_used)]
#[path = "../examples/live_studio/edit.rs"]
pub(crate) mod edit;
#[path = "../examples/live_studio/host.rs"]
mod host;
#[path = "../examples/live_studio/project.rs"]
mod project;
#[path = "../examples/live_studio/review.rs"]
pub(crate) mod review;

#[path = "../examples/live_explorer/mod.rs"]
pub(crate) mod journey;

use {
    crate::{
        Moonframe,
        app::{Hub, Launch, MainWindow, MoonframeApp},
        backends::Backends,
    },
    gpui_kit::{
        AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, MouseDownEvent, MouseUpEvent,
        component::Root, point, px, size,
    },
    moonframe_packages::paths::Folders,
    moonframe_providers::{Natives, to_json},
    serde_json::Value,
    std::{
        path::PathBuf,
        sync::Arc,
        time::{Duration, Instant},
    },
    tempfile::TempDir,
};

struct Screen {
    cx: HeadlessAppContext,
    handle: AnyWindowHandle,
    entity: Entity<MoonframeApp>,
    project: TempDir,
    dest: PathBuf,
}

impl Screen {
    fn open() -> Self {
        Self::open_project(project::stage().unwrap())
    }

    fn open_project(project: TempDir) -> Self {
        let dest = PathBuf::from(std::env::var_os("MOONFRAME_STUDIO_SHOTS").unwrap());
        let root = project.path().canonicalize().unwrap();
        let (agent, reviewer) = review::connect(root.clone());
        let studio = host::Studio::new(reviewer, None);
        let mut providers = Natives::new();
        providers.insert("studio".into(), Arc::new(move || Box::new(studio.clone())));
        Self::launch(project, providers, agent, dest, (1280., 840.))
    }

    fn launch(
        project: TempDir,
        providers: Natives,
        agent: moonframe_providers::window_agent::WindowAgent,
        dest: PathBuf,
        dimensions: (f32, f32),
    ) -> Self {
        let root = project.path().canonicalize().unwrap();
        let launch = Moonframe::new("live-studio").window_agent(agent);
        let mut cx = HeadlessAppContext::with_platform(
            crate::render_entry::window::text_system(),
            Arc::new(crate::assets::Assets::new(None)),
            gpui_platform_capture::current_headless_renderer,
        );
        cx.allow_parking();
        let ws = crate::capabilities::open_for_window(root.as_path(), false, None);
        let chrome = ws.chrome();
        let folders = Folders {
            builtin: root,
            host: None,
            user: None,
            profile: None,
            bundled: None,
        };
        let backends = Arc::new(Backends::for_app("live-studio"));
        let views = crate::launch::built_in_views();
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
            .open_window(size(px(dimensions.0), px(dimensions.1)), |win, cx| {
                let app =
                    cx.new(|cx| MoonframeApp::new(ws, chrome, folders, backends, views, win, cx));
                entity = Some(app.clone());
                let main = cx.new(|cx| MainWindow::new(app, None, win, cx));
                main.update(cx, |main, cx| {
                    main.install_capture(launch.capture.unwrap(), cx)
                });
                win.activate_window();
                cx.new(|cx| Root::new(main, win, cx))
            })
            .unwrap()
            .into();
        cx.simulate_window_scale_factor_change(handle, 1.);
        Self {
            cx,
            handle,
            entity: entity.unwrap(),
            project,
            dest,
        }
    }

    fn frame(&mut self) {
        self.cx.advance_clock(Duration::from_millis(16));
        self.cx.run_until_parked();
        self.cx
            .update_window(self.handle, |_, win, cx| {
                win.simulate_next_frame(cx);
                win.refresh();
                win.draw(cx).clear(cx);
            })
            .unwrap();
    }

    fn state(&mut self) -> Value {
        self.cx.read_entity(&self.entity, |app, _| {
            assert!(
                app.workspace.problems().is_empty(),
                "{:?}",
                app.workspace.problems()
            );
            to_json(&app.workspace.shell().state().unwrap().unwrap())
        })
    }

    fn wait(&mut self, label: &str, ready: impl Fn(&Value) -> bool) {
        let start = Instant::now();
        loop {
            self.frame();
            let state = self.state();
            if ready(&state) {
                self.frame();
                eprintln!(
                    "studio_window phase={label} app={} id={}",
                    state["app"], state["id"]
                );
                return;
            }
            if start.elapsed() > Duration::from_secs(6) {
                self.capture("failed");
                panic!("waiting for {label} in {} on {}", state["app"], state["id"]);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn phase(&mut self, phase: &str) {
        self.wait(phase, |s| {
            s["events"]
                .as_array()
                .and_then(|list| list.last())
                .is_some_and(|item| item["kind"] == phase)
        });
    }

    fn track(&mut self, active: bool) {
        self.cx.update_entity(&self.entity, |app, cx| {
            app.inspector.picking = active;
            cx.notify();
        });
        self.frame();
        self.frame();
    }

    fn inspect_proposal(&mut self, name: &str, metadata: &str) {
        self.track(true);
        let (title, detail) = self.cx.read_entity(&self.entity, |app, _| {
            let sink = app.inspector.recorded();
            let nodes = sink.borrow();
            let find = |label: &str| {
                let mut matched = nodes.iter().filter(|n| {
                    n.bounds.left() > px(508.) && n.bounds.right() < px(909.)
                        && n.bounds == n.visible
                        && matches!(&n.crumb.block, Some(crate::inspect::Pickable::Text(t)) if t == label)
                });
                let bounds = matched.next().expect("visible proposal label").bounds;
                assert!(matched.next().is_none());
                bounds
            };
            (find(name), find(metadata))
        });
        self.track(false);
        assert_eq!(detail.left(), title.left());
        assert!(detail.top() >= title.bottom());
        let ticket = self.state()["ticket"].clone();
        let center = detail.center();
        self.click(center.x.into(), center.y.into());
        assert_eq!(self.state()["ticket"], ticket);
        eprintln!("studio_window proposed_title={title:?} detail={detail:?} ticket_unchanged=true");
    }

    fn live_detail(&mut self, title: &str, detail: &str, expected: bool) {
        self.track(true);
        let start = Instant::now();
        loop {
            self.frame();
            let (titles, details) = self.cx.read_entity(&self.entity, |app, _| {
                let sink = app.inspector.recorded();
                let nodes = sink.borrow();
                let count = |label: &str| {
                    nodes.iter().filter(|node| {
                        node.bounds.left() < px(239.) && node.bounds == node.visible
                            && matches!(&node.crumb.block, Some(crate::inspect::Pickable::Text(t)) if t == label)
                    }).count()
                };
                (count(title), count(detail))
            });
            if titles > 0 && details == usize::from(expected) {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "expected {detail} visible={expected}, saw {titles} titles and {details} details"
            );
            std::thread::sleep(Duration::from_millis(8));
        }
        self.track(false);
        eprintln!("studio_window live_detail={detail:?} visible={expected}");
    }

    fn approve(&mut self, phase: &str, component: &str) {
        self.watch(component, |screen| {
            screen.click(1180., 810.);
            screen.phase(phase);
        })
    }

    fn watch(&mut self, component: &str, trigger: impl FnOnce(&mut Self)) {
        // Test windows disable automatic filesystem watching.
        let source = self.project.path().canonicalize().unwrap().join(component);
        let (events, mut reloads) = self.cx.update_entity(&self.entity, |app, cx| {
            app.watch_source_reload(source.clone(), cx).unwrap()
        });
        trigger(self);
        let deadline = Instant::now() + Duration::from_secs(5);
        while events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
            != source
        {}
        let start = Instant::now();
        loop {
            self.frame();
            if let Ok(reload) = reloads.try_recv() {
                assert_eq!(reload.4, moonframe_core::ShellReload::Full);
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "missing watcher reload"
            );
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    fn capture(&mut self, name: &str) {
        self.frame();
        self.cx
            .capture_screenshot(self.handle)
            .unwrap()
            .save(self.dest.join(format!("{name}.png")))
            .unwrap();
    }

    fn key(&mut self, key: &str) {
        self.cx
            .update_window(self.handle, |_, win, cx| {
                let mut stroke =
                    gpui_kit::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
                if key.len() == 1 {
                    stroke.key_char = Some(key.to_owned());
                }
                assert!(win.dispatch_keystroke(stroke, cx), "unhandled key {key}");
            })
            .unwrap();
        self.frame();
    }

    fn click(&mut self, x: f32, y: f32) {
        let position = point(px(x), px(y));
        self.cx
            .update_window(self.handle, |_, win, cx| {
                win.simulate_mouse_move(position, cx);
                win.dispatch_event(
                    gpui_kit::PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                win.dispatch_event(
                    gpui_kit::PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        self.frame();
    }
}

#[test]
#[ignore = "manual GPU capture, set MOONFRAME_STUDIO_SHOTS to an empty directory"]
fn review_from_pointer() {
    let mut screen = Screen::open();
    screen.wait("ready", |s| s["seq"].is_number());
    screen.capture("start");
    screen.click(78., 305.);
    screen.wait("pick", |s| s["id"] == "main.rs");
    screen.capture("pick");
    screen.click(1082., 692.);
    screen.phase("preview");
    let source = screen.project.path().join("components/file-line.luau");
    let original = std::fs::read(&source).unwrap();
    screen.live_detail("main.rs", "12 KB", false);
    screen.click(960., 810.);
    screen.phase("declined");
    assert_eq!(std::fs::read(&source).unwrap(), original);
    screen.click(1082., 692.);
    screen.phase("preview");
    assert!(screen.state()["ticket"].is_string());
    screen.inspect_proposal("main.rs", "12 KB");
    screen.capture("proposal");
    screen.approve("applied", "components/file-line.luau");
    assert_ne!(std::fs::read(&source).unwrap(), original);
    screen.live_detail("main.rs", "12 KB", true);
    screen.capture("applied");
    screen.click(65., 161.);
    screen.wait("open", |s| s["open"]["docs"] == true);
    screen.click(88., 207.);
    screen.wait("select", |s| s["id"] == "docs/notes.txt");
    screen.live_detail("notes.txt", "2 KB", true);
    screen.click(1206., 28.);
    screen.phase("preview");
    screen.capture("inverse");
    screen.approve("undone", "components/file-line.luau");
    screen.live_detail("notes.txt", "2 KB", false);
    assert_eq!(std::fs::read(&source).unwrap(), original);
    let state = screen.state();
    assert_eq!(state["open"]["docs"], true);
    assert_eq!(state["id"], "docs/notes.txt");
    screen.capture("restored");
}

#[test]
#[ignore = "manual GPU capture, set MOONFRAME_STUDIO_SHOTS to an empty directory"]
fn inspect_inbox_without_opening() {
    const COMPONENT: &str = "components/message-line.luau";
    let mut screen = Screen::open();
    let source = screen.project.path().join(COMPONENT);
    let original = std::fs::read(&source).unwrap();
    screen.wait("ready", |s| s["seq"].is_number());
    screen.click(269., 35.);
    screen.wait("inbox", |s| s["app"] == "inbox");
    screen.click(76., 166.);
    screen.wait("read", |s| s["opened"] == "design");
    screen.click(97., 697.);
    for key in ["d", "r", "a", "f", "t"] {
        screen.key(key);
    }
    screen.wait("draft", |s| s["draft"] == "draft");
    screen.capture("inbox-open");
    screen.click(1065., 30.);
    screen.wait("armed", |s| s["inspecting"] == true);
    screen.key("escape");
    screen.wait("cancelled", |s| s["inspecting"].is_null());
    assert_eq!(screen.state()["id"], "design");
    screen.click(1065., 30.);
    screen.wait("picking", |s| s["inspecting"] == true);
    screen.click(60., 241.);
    screen.wait("inspected", |s| {
        s["id"] == "release" && s["inspecting"].is_null()
    });
    let preserved = |state: &Value, text: &str| {
        assert_eq!(state["opened"], "design");
        assert_eq!(state["id"], "release");
        assert_eq!(state["draft"], text);
        assert_eq!(state["drafts"]["design"], text);
        assert!(state["drafts"]["release"].is_null());
    };
    preserved(&screen.state(), "draft");
    screen.capture("inspected");
    screen.click(960., 692.);
    screen.phase("answer");
    let state = screen.state();
    let answer = state["events"].as_array().unwrap().last().unwrap();
    assert_eq!(answer["id"], "release");
    assert!(
        answer["text"].as_str().unwrap().contains("239 < 240"),
        "{answer}"
    );
    screen.capture("why");
    screen.click(1082., 692.);
    screen.phase("preview");
    screen.live_detail("Friday release", "09:35", false);
    screen.click(960., 810.);
    screen.phase("declined");
    assert_eq!(std::fs::read(&source).unwrap(), original);
    screen.click(1082., 692.);
    screen.phase("preview");
    assert!(screen.state()["ticket"].is_string());
    screen.inspect_proposal("Friday release", "09:35");
    screen.capture("preview");
    screen.approve("applied", COMPONENT);
    assert_ne!(std::fs::read(&source).unwrap(), original);
    screen.live_detail("Friday release", "09:35", true);
    preserved(&screen.state(), "draft");
    screen.capture("applied");
    screen.click(97., 697.);
    screen.key("s");
    screen.wait("continued", |s| s["draft"] == "drafts");
    screen.click(1206., 28.);
    screen.phase("preview");
    screen.capture("inverse");
    screen.approve("undone", COMPONENT);
    screen.live_detail("Friday release", "09:35", false);
    preserved(&screen.state(), "drafts");
    assert_eq!(std::fs::read(&source).unwrap(), original);
    screen.capture("restored");
    eprintln!("studio_window reader=design inspected=release draft_bytes=5->6 restored=true");
}

/// Compare ordinary selection with the picker idle. Only replace Luau
/// inputs, so both arms use the same host, provider and staged line source.
#[test]
#[ignore = "manual GPU benchmark, run scripts/explorer/unified/measure.py"]
fn inbox_open_cost() {
    let project = project::stage().unwrap();
    let source = PathBuf::from(std::env::var_os("MOONFRAME_STUDIO_INPUT").unwrap());
    for folder in ["", "components"] {
        for entry in std::fs::read_dir(source.join(folder)).unwrap() {
            let file = entry.unwrap();
            if file.path().extension().is_some_and(|ext| ext == "luau") {
                std::fs::copy(
                    file.path(),
                    project.path().join(folder).join(file.file_name()),
                )
                .unwrap();
            }
        }
    }
    let mut screen = Screen::open_project(project);
    screen.wait("ready", |s| s["seq"].is_number());
    screen.click(269., 35.);
    screen.wait("inbox", |s| s["app"] == "inbox");
    for i in 0..28 {
        let (y, row) = if i % 2 == 0 {
            (166., "design")
        } else {
            (241., "release")
        };
        let start = Instant::now();
        screen.click(60., y);
        let us = start.elapsed().as_micros();
        let state = screen.state();
        assert_eq!(state["id"], row);
        if let Some(opened) = state.get("opened") {
            assert_eq!(opened, row);
        }
        eprintln!("inbox_open,{i},{row},{us}");
    }
}

#[test]
#[ignore = "manual GPU capture, set MOONFRAME_STUDIO_SHOTS to an empty directory"]
fn live_files_review() {
    let project = journey::stage().unwrap();
    let connected = std::env::var_os("MOONFRAME_EXPLORER_STDIO").is_some_and(|v| v == "1");
    let (agent, review) = journey::connect(project.path().canonicalize().unwrap(), connected);
    let mut providers = Natives::new();
    providers.insert("files".into(), Arc::new(|| Box::new(journey::Files)));
    providers.insert("review".into(), Arc::new(move || Box::new(review.clone())));
    let mut screen = Screen::launch(
        project,
        providers,
        agent,
        PathBuf::from(std::env::var_os("MOONFRAME_STUDIO_SHOTS").unwrap()),
        (920., 540.),
    );
    let phase = |s: &mut Screen, p: &str| {
        s.wait(p, |v| {
            assert_ne!(v["reply"]["phase"], "error", "{v}");
            v["reply"]["phase"] == p && v["pending"] != true
        });
        eprintln!("live_files {p} {}", s.state()["reply"]);
        let state = s.state();
        let reply = &state["reply"];
        if p == "preview" {
            let reverse = reply["reverse"] == true;
            let row = &reply["sample"][1];
            assert_eq!(row["width"], 239);
            assert_eq!(row["before"]["detail"] == "12 KB", reverse);
            assert_eq!(row["after"]["detail"] == "12 KB", !reverse);
            let minimum = reply["next"].as_u64().unwrap();
            assert_eq!(
                reply["sample"][0]["after"]["detail"] == "12 KB",
                minimum <= 210
            );
            assert_eq!(reply["sample"][2]["after"]["detail"], "12 KB");
            s.capture(if reverse {
                "inverse"
            } else {
                "preview"
            });
        } else {
            s.capture(p);
        }
    };
    screen.live_detail("main.rs", "12 KB", false);
    screen.capture("start");
    screen.click(70., 152.);
    screen.click(450., 128.);
    phase(&mut screen, "explain");
    let state = screen.state();
    assert_eq!(state["reply"]["width"], 239);
    assert_eq!(state["reply"]["minimum"], 240);
    assert!(state["reply"].get("ticket").is_none());
    let request = |s: &mut Screen| {
        s.click(318., 128.);
        if !connected {
            phase(s, "inspect");
            s.click(350., 269.);
        }
        phase(s, "preview");
    };
    let decision_y = if connected {
        440.
    } else {
        430.
    };
    request(&mut screen);
    screen.click(391., decision_y);
    phase(&mut screen, "rejected");
    request(&mut screen);
    let approve = |s: &mut Screen, expected: &str| {
        s.watch("mods/explorer/main.luau", |s| {
            s.click(310., decision_y);
            phase(s, expected);
        });
    };
    approve(&mut screen, "applied");
    screen.live_detail("main.rs", "12 KB", true);
    screen.click(60., 105.);
    screen.click(60., 153.);
    screen.click(65., 128.);
    screen.capture("work");
    screen.click(450., 128.);
    phase(&mut screen, "preview");
    approve(&mut screen, "undone");
    screen.live_detail("main.rs", "12 KB", false);
    screen.capture("restored");
    screen.cx.read_entity(&screen.entity, |app, _| {
        let state = to_json(
            &app.workspace
                .slot("explorer#files")
                .unwrap()
                .state()
                .unwrap()
                .unwrap(),
        );
        assert_eq!(state["open"]["docs"], true);
        assert_eq!(state["open"]["tests"], true);
        assert_eq!(state["selected"], "docs/notes.txt");
    });
}
