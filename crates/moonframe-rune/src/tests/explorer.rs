#[path = "../../../moonframe/src/e2e/files_frame.rs"]
mod files_frame;
#[cfg(all(not(feature = "sealed"), any(target_os = "macos", target_os = "linux")))]
mod review;
#[cfg(all(not(feature = "sealed"), any(target_os = "macos", target_os = "linux")))]
mod vision;

use {
    crate::tests::{click_at, folder, open, rect_of, settle, shows},
    files_frame::{Study, Width},
    moonframe_core::Data,
    rune::{Key, KeyEvent, Mods},
    std::fs,
};

#[test]
fn files_tab_selects_opens_and_filters_by_keyboard() {
    let dir = folder(
        r#"return mod { view=function() return ui.mount { "explorer",id="files",props={framed=true,id="files"} } end }"#,
    );
    fs::create_dir_all(dir.path().join("mods/explorer")).unwrap();
    fs::write(
        dir.path().join("mods/explorer/main.luau"),
        include_str!("../../../../app/mods/explorer/main.luau"),
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("mods/editor")).unwrap();
    fs::write(
        dir.path().join("mods/editor/main.luau"),
        include_str!("../../../../app/mods/editor/main.luau"),
    )
    .unwrap();
    let mut window = open(dir.path());
    window.update(|ui, _| {
        let file = |name: &str| {
            Data::map([
                ("name", Data::from(name)),
                ("dir", Data::Bool(false)),
                ("ignored", Data::Bool(false)),
                ("size", Data::Integer(12000)),
            ])
        };
        ui.workspace_mut().set_host(
            "files",
            Data::map([
                ("root", Data::from("sample")),
                ("path", Data::from("/sample")),
                ("available", Data::Bool(true)),
                (
                    "dirs",
                    Data::map([(
                        "",
                        Data::List(vec![file("README.md"), file("one.rs"), file("two.rs")]),
                    )]),
                ),
            ]),
        );
    });
    settle(&mut window);
    assert!(shows(&window, "12 KB"));
    let rect = rect_of(&window, |el| el.text.as_deref() == Some("README.md"));
    let [x, y, w, h] = rect;
    window.pointer_down(x + w / 2., y + h / 2.);
    window.pointer_up(x + w / 2., y + h / 2.);
    window.frame(crate::tests::FRAME);
    window.frame(crate::tests::FRAME);
    {
        let ws = window.state.workspace();
        let state = ws.slot("explorer#files").unwrap().state().unwrap().unwrap();
        assert_eq!(state.get("selected"), Some(&Data::from("README.md")));
        assert!(ws.topic("tabs/main/open").is_none());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
    click_at(&mut window, rect);
    {
        let ws = window.state.workspace();
        assert_eq!(
            ws.topic("tabs/main/open").and_then(|msg| msg.get("title")),
            Some(&Data::from("README.md")),
            "{:?}",
            ws.problems()
        );
    }
    let field = rect_of(&window, |el| el.role == "textbox");
    click_at(&mut window, field);
    for key in [Key::Text(".rs".into()), Key::Down, Key::Enter] {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        settle(&mut window);
    }
    assert!(!shows(&window, "README.md"));
    let state = window
        .state
        .workspace()
        .slot("explorer#files")
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(
        state.get("selected"),
        Some(&Data::from("two.rs")),
        "{state:?}"
    );
    window.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    settle(&mut window);
    assert!(shows(&window, "README.md"));
}

#[test]
fn an_expanding_list_has_a_viewport_inside_its_panel() {
    let dir = folder(
        r#"
        return mod {
            init = function() return 1 end,
            update = function(_, n) return n end,
            view = function(n)
                return ui.panel {title="Viewport", grow=true,
                    ui.list {id="rows", count=n, row_height=24,
                        row=function(i) return ui.text("row "..i) end}}
            end
        }
    "#,
    );
    let mut window = open(dir.path());
    for n in [10000, 1, 10000] {
        window.update(|ui, _| {
            ui.send(
                moonframe_core::SHELL,
                moonframe_core::SHELL,
                Data::Integer(n),
            )
        });
        for _ in 0..4 {
            window.frame(crate::tests::FRAME);
            window.update(|ui, tx| {
                ui.refill_lists(tx);
            });
        }
        let lists = window.state.lists.borrow();
        let list = lists.values().find(|list| list.id == "rows").unwrap();
        let height = list.seen.get().viewport[1];
        assert!(
            height > 0. && height <= 600.,
            "viewport {height}, built {:?}",
            list.window
        );
        assert!(
            list.window.len <= moonframe_core::ListWindow::FIRST.len,
            "built {:?}",
            list.window
        );
    }
}

#[test]
fn a_click_reaches_a_running_provider_before_the_next_poll() {
    use {
        moonframe_providers::{Event, Natives, Providers},
        std::{
            sync::{Arc, mpsc},
            time::Duration,
        },
    };
    let dir = folder(
        r#"return mod {
        update=function(_,msg) return nil,{{to="provider:files",msg={open=msg}}} end,
        view=function(_,app)
            local files = app.files
            local opened = files and files.dirs and files.dirs.nested
            return ui.button {if opened then "Close" else "Open",msg="nested"}
        end
    }"#,
    );
    let data = tempfile::tempdir().unwrap();
    fs::create_dir(data.path().join("nested")).unwrap();
    let path = data.path().to_owned();
    fs::create_dir_all(dir.path().join("providers/files")).unwrap();
    fs::write(
        dir.path().join("providers/files/provider.toml"),
        "kind = 'native'\npublish = 'latest'",
    )
    .unwrap();
    let mut window = open(dir.path());
    let (sender, events) = mpsc::channel();
    let (wake, ready) = mpsc::channel();
    window.state.events = Some(events);
    assert!(
        window
            .state
            .workspace_mut()
            .trace_view(moonframe_core::SHELL, true)
    );
    let mut natives = Natives::new();
    natives.insert(
        "files".into(),
        Arc::new(move || moonframe_docs::explorer::at(&path)),
    );
    window.state.providers = Some(Providers::start_with(
        dir.path().into(),
        dir.path().join("build"),
        Arc::new(move |event| {
            let published = matches!(event, Event::Newest { .. });
            let _ = sender.send(event);
            if published {
                let _ = wake.send(());
            }
        }),
        natives,
    ));
    // Wait for the provider's wake, then let the real Rune host install the
    // result. Publications share one mailbox, so a wake can find its packet
    // taken with an earlier one, and the host drains events on a budget,
    // leaving the rest for its next frame: drain and draw until the view
    // shows `label`, built from the provider's input.
    let next = |window: &mut rune::Runtime<crate::Ui>, label: &str| {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        ready.recv_timeout(Duration::from_secs(4)).unwrap();
        loop {
            window.update(|ui, _| {
                ui.take_events();
            });
            window.frame(crate::tests::FRAME);
            let input = window
                .state
                .workspace()
                .slot(moonframe_core::SHELL)
                .unwrap()
                .drawn_input("files");
            if let Some(input) = input
                && shows(window, label)
            {
                return input;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "never showed {label} from the provider's input"
            );
            let _ = ready.recv_timeout(Duration::from_millis(10));
        }
    };
    let startup = next(&mut window, "Open");
    assert!(startup.worker.is_some());
    assert_eq!(startup.dispatch, None);
    let [x, y, w, h] = rect_of(&window, |el| el.text.as_deref() == Some("Open"));
    window.pointer_down(x + w / 2., y + h / 2.);
    window.pointer_up(x + w / 2., y + h / 2.);
    window.frame(crate::tests::FRAME);
    assert!(!window.state.workspace().has_outgoing());
    let click = next(&mut window, "Close");
    assert_eq!(click.worker, startup.worker);
    assert!(click.dispatch.is_some());
    assert_eq!(click.revision.request, startup.revision.request + 1);

    // A different window origin cannot clear the folder opened by `Origin(None)`.
    window
        .state
        .providers
        .as_mut()
        .unwrap()
        .send_for(
            "files",
            moonframe_core::SHELL,
            7,
            Data::map([("open", Data::from(""))]),
        )
        .unwrap();
    assert!(ready.recv_timeout(Duration::from_millis(150)).is_err());
    assert!(shows(&window, "Close"));

    // Clearing through the original origin closes the folder and advances dispatch.
    window
        .state
        .providers
        .as_mut()
        .unwrap()
        .send(
            "files",
            moonframe_core::SHELL,
            Data::map([("open", Data::from(""))]),
        )
        .unwrap();
    let second = next(&mut window, "Open");
    assert_eq!(second.worker, click.worker);
    assert!(second.dispatch > click.dispatch);
    assert_eq!(second.revision.request, click.revision.request + 2);
}

#[test]
fn a_stale_wake_leaves_the_window_idle_and_only_the_winning_revision_draws() {
    use {
        moonframe_core::{SHELL, perf::ProviderRevision},
        moonframe_providers::{Handle, Publish, latest::Latest},
        std::{
            sync::{Arc, mpsc},
            time::Duration,
        },
    };
    let dir = folder(
        r#"return mod {view=function(_,app)
        return ui.list { id="results",count=1,row_height=24,
            row=function() return ui.text(app.search or "waiting") end }
    end}"#,
    );
    let mut window = open(dir.path());
    let (sender, events) = mpsc::channel();
    let handle = Handle::with_publish(
        "search",
        dir.path(),
        Data::Nil,
        Arc::new(move |event| sender.send(event).unwrap()),
        Publish::Latest,
    );
    window.state.events = Some(events);
    let (sent, ready) = mpsc::channel();
    let (release, paused) = mpsc::channel();
    let wait = Duration::from_secs(3);
    let job = Latest::start(
        "search",
        "first",
        move |text, _, _| {
            if text == "winner" {
                paused.recv_timeout(wait).unwrap();
            }
            Some(Data::from(text))
        },
        move |data, revision| {
            handle.publish_revision(data, revision);
            sent.send(()).unwrap();
        },
    )
    .unwrap();
    ready.recv_timeout(wait).unwrap();
    let before = window.state.workspace().views_run();
    job.trigger().update(|text| *text = "winner");
    assert!(!window.state.take_events());
    assert_eq!(window.state.workspace().views_run(), before);
    assert!(shows(&window, "waiting"));
    release.send(()).unwrap();
    ready.recv_timeout(wait).unwrap();
    window.update(|ui, _| assert!(ui.take_events()));
    settle(&mut window);
    assert!(shows(&window, "winner"));
    assert!(!shows(&window, "first"));
    let ws = window.state.workspace();
    assert_eq!(
        ws.host_revision("search"),
        Some(ProviderRevision {
            request: 2,
            generation: 2
        })
    );
    let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None).unwrap();
    let rows = tree.nodes.iter().find_map(|n| n.list.as_deref()).unwrap();
    assert_eq!(rows.built.len, 1);
    assert_eq!(rows.count, 1);
}

const OWNER: &str = "explorer#files";

fn panes(source: &str) -> (tempfile::TempDir, rune::Runtime<crate::Ui>) {
    let dir = panes_project(source);
    let window = open_panes(dir.path());
    (dir, window)
}

fn panes_project(source: &str) -> tempfile::TempDir {
    project_with_shell(
        source,
        r#"
        return mod {
            init = function(previous) return previous or 241 end,
            update = function(_, width) return width end,
            view = function(width)
                return ui.row { grow = true, gap = "none",
                    ui.column { width = width, shrink = false,
                        ui.mount { "explorer", id = "files", props = { framed = true, id = "files" } },
                    },
                    ui.column { width = 320, ui.mount "explorer" },
                }
            end,
        }
    "#,
    )
}

fn project_with_shell(source: &str, shell: &str) -> tempfile::TempDir {
    let dir = folder(shell);
    fs::create_dir_all(dir.path().join("mods/explorer")).unwrap();
    fs::write(dir.path().join("mods/explorer/main.luau"), source).unwrap();
    dir
}

fn open_panes(root: &std::path::Path) -> rune::Runtime<crate::Ui> {
    let mut window = open(root);
    window.update(|ui, _| {
        let mut entries = vec![
            Data::map([("name", Data::from("src")), ("dir", Data::Bool(true))]),
            Data::map([
                ("name", Data::from("readme.md")),
                ("size", Data::Integer(0)),
            ]),
            Data::map([("name", Data::from("unknown.rs"))]),
        ];
        entries
            .extend((0..500).map(|i| Data::map([("name", Data::String(format!("file{i}.rs")))])));
        let main = Data::map([
            ("name", Data::from("main.rs")),
            ("size", Data::Integer(12000)),
        ]);
        ui.workspace_mut().set_host(
            "files",
            Data::map([
                ("root", Data::from("sample")),
                ("path", Data::from("/sample")),
                ("available", Data::Bool(true)),
                (
                    "dirs",
                    Data::map([("", Data::List(entries)), ("src", Data::List(vec![main]))]),
                ),
            ]),
        );
        ui.send(OWNER, OWNER, Data::map([("toggle", Data::from("src"))]));
    });
    settle(&mut window);
    window
}

// The fixture's two columns share a parent. Find the left allocation by
// its fixed sibling, without assuming it has reached the requested width.
fn pane_allocation(elements: &[rune::ElementInfo], width: i64) -> f32 {
    let sidebar = elements
        .iter()
        .find(|el| {
            let [x, _, w, h] = el.rect;
            x > 0. && w == 320. && h > 100.
        })
        .unwrap();
    let pane = elements
        .iter()
        .find(|el| el.parent == sidebar.parent && el.rect[0] == 0. && el.rect[3] > 100.)
        .unwrap();
    assert_eq!(pane.target[2], width as f32);
    pane.rect[2]
}

fn observe_files(
    window: &rune::Runtime<crate::Ui>,
    phase: &str,
    width: i64,
) -> files_frame::Observation {
    let elements = window.elements();
    let allocated = pane_allocation(&elements, width);
    let size = elements
        .iter()
        .find(|el| el.text.as_deref() == Some("12 KB"));
    if phase == "settled" {
        assert_eq!(allocated, width as f32);
        if let Some(label) = size {
            let [_, _, w, h] = label.visible;
            assert!(w > 0. && h > 0.);
        }
    }
    let observed = files_frame::Observation::read(&window.state.workspace(), OWNER, size.is_some());
    observed.record("Rune", phase, width, allocated);
    observed
}

fn check_labels(window: &rune::Runtime<crate::Ui>, phase: &str, width: i64) {
    let elements = window.elements();
    let allocated = pane_allocation(&elements, width);
    assert!(
        elements
            .iter()
            .any(|el| el.role == "textbox" && el.focused && el.rect[0] < allocated)
    );
    let name = elements
        .iter()
        .position(|el| el.text.as_deref() == Some("main.rs"))
        .unwrap();
    let icon = elements[..name]
        .iter()
        .rev()
        .find(|el| el.parent == elements[name].parent)
        .unwrap();
    eprintln!(
        "width-first,Rune,{phase},{width},{allocated},icon,{:?}",
        icon.rect
    );
    assert_eq!(icon.rect, icon.target);
    assert_eq!(elements[name].rect, elements[name].target);
    for text in ["main.rs", "12 KB", "0 B"] {
        let mut labels = elements
            .iter()
            .filter(|el| el.text.as_deref() == Some(text));
        let found = labels.next();
        eprintln!(
            "width-first,Rune,{phase},{width},{allocated},{text},{:?}",
            found.map(|el| (el.rect, el.visible, el.exiting, el.opacity))
        );
        assert_eq!(found.is_some(), text == "main.rs" || width >= 240);
        assert!(labels.next().is_none());
        if let Some(label) = found {
            assert!(!label.exiting && label.opacity == 1.);
            let [x, _, w, h] = label.rect;
            assert_eq!(label.rect, label.visible);
            assert!(x + w <= allocated);
            // A width or height still growing from zero can clip the new text.
            assert!(w + 0.5 >= label.target[2] && h + 0.5 >= label.target[3]);
        }
    }
}

#[test]
fn files_sizes_follow_the_allocated_pane() {
    check_widths(Width::Measured);
}

#[test]
fn files_known_width_on_first_draw() {
    check_widths(Width::Exact);
}

#[test]
fn files_width_band_on_first_draw() {
    check_widths(Width::Band);
}

fn width_project(source: &str, mode: Width) -> tempfile::TempDir {
    match mode.shell() {
        Some(shell) => project_with_shell(source, shell),
        None => panes_project(source),
    }
}

fn check_widths(mode: Width) {
    use {crate::tests::FRAME, moonframe_core::SHELL};
    let known = mode != Width::Measured;
    let dir = width_project(files_frame::SOURCE, mode);
    let mut window = open_panes(dir.path());
    let field = rect_of(&window, |el| el.role == "textbox" && el.rect[0] < 200.);
    click_at(&mut window, field);
    let press = |window: &mut rune::Runtime<crate::Ui>, key| {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        settle(window);
    };
    press(&mut window, Key::Down);
    press(&mut window, Key::Down);
    let cursor = observe_files(&window, "cursor", 241);
    press(&mut window, Key::Enter);
    let mut previous = observe_files(&window, "enter", 241);
    previous.check_enter(&cursor);
    for &width in mode.steps() {
        let start = window.state.workspace().views_run();
        let commits = window.stats.commits;
        window.update(|ui, _| ui.send(SHELL, SHELL, Data::Integer(width)));
        window.frame(FRAME);
        assert_eq!(window.stats.commits, commits + 1);
        let first_views = window.state.workspace().views_run() - start;
        let first = observe_files(&window, "first", width);
        if known {
            check_labels(&window, "first", width);
            first.check_first(width);
        }
        settle(&mut window);
        // The measured strip stops at 240. The actual pane keeps growing.
        let settled = observe_files(&window, "settled", width);
        settled.check_settled(&first, width);
        if known {
            check_labels(&window, "settled", width);
        }
        let runs = {
            let ws = window.state.workspace();
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            let state = ws.slot(OWNER).unwrap().state().unwrap().unwrap();
            assert_eq!(
                state.get("paneWidth").and_then(Data::as_f64),
                (!known).then_some(width.min(240) as f64)
            );
            assert_eq!(state.get("selected"), Some(&Data::from("src/main.rs")));
            let sizes: Vec<_> = window
                .elements()
                .iter()
                .filter(|el| el.text.as_deref() == Some("0 B"))
                .map(|el| el.rect)
                .collect();
            assert_eq!(sizes.len(), usize::from(width >= 240));
            assert!(sizes.iter().all(|rect| rect[0] < width as f32));
            let list = ws.list(OWNER, "tree").unwrap();
            assert!(list.rows.len() < list.count);
            ws.views_run()
        };
        if mode == Width::Band {
            settled.check_band("Rune", width, &previous, &first, first_views, runs - start);
        }
        previous = settled;
        settle(&mut window);
        assert_eq!(window.state.workspace().views_run(), runs);
    }
    window.key(KeyEvent {
        key: Key::Down,
        mods: Mods::default(),
    });
    settle(&mut window);
    let state = window
        .state
        .workspace()
        .slot(OWNER)
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.get("cursor"), Some(&Data::Integer(1)));
    // Deliver the keyboard reveal before taking over with the wheel.
    window.update(|ui, tx| {
        ui.refill_lists(tx);
    });
    window.frame(FRAME);
    window.wheel(100., 180., -2400.);
    for _ in 0..4 {
        window.frame(FRAME);
        window.update(|ui, tx| {
            ui.refill_lists(tx);
        });
    }
    let offset = |window: &rune::Runtime<crate::Ui>| {
        window
            .state
            .lists
            .borrow()
            .values()
            .find(|list| list.owner == OWNER)
            .unwrap()
            .seen
            .get()
            .offset[1]
    };
    let scrolled = offset(&window);
    assert!(scrolled > 0.);
    let start = window.state.workspace().list(OWNER, "tree").unwrap().start;
    assert!(start > 0);
    window.update(|ui, _| ui.send(SHELL, SHELL, Data::Integer(239)));
    settle(&mut window);
    assert_eq!(offset(&window), scrolled);
    assert_eq!(
        window.state.workspace().list(OWNER, "tree").unwrap().start,
        start
    );
}

#[test]
#[ignore = "timing experiment, optionally set MOONFRAME_EXPLORER_BASE to a previous main.luau"]
fn files_resize_cost() {
    use {crate::tests::FRAME, moonframe_core::SHELL, std::time::Instant};
    let run = |version: &str, source: &str| {
        let (_dir, mut window) = panes(source);
        assert!(shows(&window, "12 KB"));
        for (scenario, low) in [("fixed", 241), ("resize", 240), ("cross", 239)] {
            let mut samples = Vec::new();
            for i in 0..110 {
                let width = if i % 2 == 0 {
                    low
                } else {
                    241
                };
                let start = Instant::now();
                window.update(|ui, _| ui.send(SHELL, SHELL, Data::Integer(width)));
                window.frame(FRAME);
                window.frame(FRAME);
                if i >= 10 {
                    samples.push(start.elapsed());
                }
            }
            assert!(shows(&window, "12 KB"));
            for (index, duration) in samples.iter().enumerate() {
                eprintln!(
                    "sample,{version},{scenario},{index},{}",
                    duration.as_nanos()
                );
            }
            samples.sort_unstable();
            eprintln!(
                "{version} {scenario} p50 {:?} p95 {:?}",
                samples[49], samples[94]
            );
        }
    };
    if let Some(path) = std::env::var_os("MOONFRAME_EXPLORER_BASE") {
        run("baseline", &fs::read_to_string(path).unwrap());
    }
    run(
        "current",
        include_str!("../../../../app/mods/explorer/main.luau"),
    );
}

#[test]
#[ignore = "headless Files timing, run in isolation"]
fn files_width_cost() {
    measure_widths(Study::First);
}

#[test]
#[ignore = "headless Files timing, run in isolation"]
fn files_width_band_cost() {
    measure_widths(Study::Band);
}

fn measure_widths(study: Study) {
    use {crate::tests::FRAME, moonframe_core::SHELL, std::time::Instant};
    study.variants(|version, source, mode| {
        let dir = width_project(source, mode);
        let mut window = open_panes(dir.path());
        study.samples("Rune", version, |width| {
            let before = window.state.workspace().views_run();
            let start = Instant::now();
            window.update(|ui, _| ui.send(SHELL, SHELL, Data::Integer(width)));
            window.frame(FRAME);
            let first = start.elapsed();
            window.frame(FRAME);
            let both = start.elapsed();
            let views = window.state.workspace().views_run();
            (first, both, views - before)
        });
        assert!(shows(&window, "12 KB"));
    });
}
