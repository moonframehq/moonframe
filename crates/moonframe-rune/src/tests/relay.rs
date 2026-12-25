#[path = "host_parity_rune.rs"]
mod host_parity;
#[path = "../../../moonframe/src/e2e/relay_shared.rs"]
mod shared;
use {
    crate::{
        Moonframe, Ui, WindowAgent, on_key, poll,
        tests::{FRAME, click_at, rect_of, settle},
        view, watch,
    },
    moonframe_core::Workspace,
    rune::{
        Env, Key, KeyEvent, Mods, Runtime,
        accesskit::{Action, Role},
        render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer},
    },
    shared::{Case, GRANT, Host, Peer, expected, feed},
    std::{
        sync::{Arc, mpsc},
        time::Instant,
    },
};

impl Host for Runtime<Ui> {
    fn pick<R>(
        &mut self,
        (x, y): (f32, f32),
        visit: impl FnOnce(&Workspace, &moonframe_core::LayoutHit) -> R,
    ) -> R {
        self.update(|ui, _| ui.track_layout(true));
        assert!(Ui::layout_at(self, x, y, |_| ()).is_none());
        settle(self);
        assert!(Ui::layout_at(self, -1., y, |_| ()).is_none());
        assert!(Ui::layout_at(self, 20., 20., |_| ()).is_none());
        let result = Ui::layout_at(self, x, y, |hit| visit(&self.state.workspace(), hit))
            .expect("visible private layout");
        eprintln!(
            "visible_hit,Rune,draw={},point=({x},{y}),miss_rejected=true",
            self.stats.commits
        );
        self.update(|ui, _| ui.track_layout(false));
        assert!(Ui::layout_at(self, x, y, |_| ()).is_none());
        settle(self);
        assert!(!self.state.workspace().has_outgoing());
        result
    }

    fn read<R>(&mut self, read: impl FnOnce(&Workspace) -> R) -> R {
        read(&self.state.workspace())
    }
}

fn observe(
    w: &Runtime<Ui>,
    case: Case,
    stage: &str,
    edited: bool,
    inert: bool,
) -> ([f32; 4], shared::Row) {
    let elements = w.elements();
    let rect = |text: &str| {
        let mut hits = elements
            .iter()
            .filter(|el| el.text.as_deref() == Some(text) && el.opacity > 0. && !el.exiting);
        let hit = hits.next().unwrap();
        assert!(hits.next().is_none());
        assert_eq!(hit.rect, hit.visible);
        hit.visible
    };
    let name = rect("Bea");
    let row = case.observe("Rune", stage, name, rect("9:42"), edited, w.stats.commits);
    let tree = w.accessibility_tree();
    let labels: Vec<_> = tree
        .nodes
        .iter()
        .filter_map(|(_, n)| {
            n.label()
                .map(|l| (l, n.role(), n.supports_action(Action::Click)))
        })
        .collect();
    assert_eq!(
        labels.contains(&("B Bea 9:42 Bye", Role::Button, true)),
        !inert
    );
    eprintln!("relay_ax,Rune,{stage},{labels:?}");
    assert_eq!(
        tree.nodes.iter().any(|(_, n)| n.role() == Role::TextInput),
        !inert
    );
    assert_eq!(
        tree.nodes
            .iter()
            .any(|(_, n)| n.supports_action(Action::Click)),
        !inert
    );
    (name, row)
}

fn preview(ws: Workspace, case: Case, undo: bool) -> shared::Row {
    let dir = tempfile::tempdir().unwrap();
    let ui = Ui::open(dir.path().to_owned(), None);
    *ui.workspace_mut() = ws;
    let mut w = Runtime::new(ui, view, (case.width as f32, 600.), Env::new(true, 1.));
    settle(&mut w);
    let (pos, row) = observe(
        &w,
        case,
        if undo {
            "inverse"
        } else {
            "preview"
        },
        !undo,
        true,
    );
    click_at(&mut w, pos);
    assert!(!w.state.workspace().has_outgoing());
    row
}

fn focused(w: &Runtime<Ui>) {
    assert!(
        w.elements()
            .iter()
            .any(|el| el.focused && el.role == "textbox")
    );
}

fn rgba(w: &mut Runtime<Ui>, gpu: &Gpu, renderer: &mut Renderer) -> Vec<u8> {
    let target = Offscreen::new(&gpu.device, 800, 600);
    renderer.upload_images(&gpu.device, &gpu.queue, &mut w.images);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        &mut w.text.atlas,
        &w.instances,
        (800, 600),
    );
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(&mut encoder, &target.view, [0., 0., 0., 1.]);
    target.copy(&mut encoder);
    renderer.submit(&gpu.queue, encoder);
    target.read(&gpu.device)
}

#[test]
fn clipped_and_stale_picks_are_rejected() {
    let dir = shared::project(260);
    let ui = Ui::open(dir.path().to_owned(), None);
    feed(&mut ui.workspace_mut(), "", "fake");
    let w = &mut Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    w.poll = Some(poll);
    settle(w);
    w.update(|ui, _| ui.track_layout(true));
    settle(w);
    Ui::layout_at(w, 70., 210., |hit| {
        shared::reorder(&mut w.state.workspace_mut(), hit)
    })
    .unwrap();
    w.update(|ui, _| {
        ui.track_layout(false);
        ui.track_layout(true);
    });
    assert!(Ui::layout_at(w, 70., 210., |_| ()).is_none());
    settle(w);
    w.set_viewport((800., 218.), 1.);
    settle(w);
    let point = w.element_at(70., 210.).unwrap();
    assert!(
        w.elements()
            .iter()
            .any(|el| el.path == point.path() && el.visible != el.rect)
    );
    assert!(Ui::layout_at(w, 70., 210., |_| ()).is_none());
    w.set_viewport((800., 600.), 1.);
    settle(w);
    assert!(Ui::layout_at(w, 70., 210., |_| ()).is_some());
    eprintln!(
        "visible_controls,Rune,wrong_owner=denied,copy=missing,reorder=stale,reenable=empty,clipped=rejected"
    );
}

fn run(case: Case, gpu: Option<&Gpu>) {
    let dir = shared::project(case.width);
    let ui = Ui::open(dir.path().to_owned(), None);
    feed(&mut ui.workspace_mut(), "", "fake");
    let mut w = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    w.on_key = Some(on_key);
    w.poll = Some(poll);
    settle(&mut w);
    let (agent, client) = WindowAgent::new(GRANT);
    Moonframe::new("relay")
        .window_agent(agent)
        .configure_capture(&mut w.state);
    let (send, wakes) = mpsc::channel();
    w.state
        .install_agent(move |drain| send.send(drain).unwrap());
    let peer = Peer::start(client, || {
        while let Ok(drain) = wakes.try_recv() {
            assert!(!w.update_if(drain));
        }
    });
    case.live(&w.state.workspace(), false, false);
    let untouched = advance(&mut w);
    assert_eq!(untouched, 0);
    observe(&w, case, "initial", false, false);
    let mut renderer = gpu.map(|g| (g, Renderer::new(&g.device, OFFSCREEN_FORMAT)));
    let mut next = Some(shared::initial_grant());
    for undo in [false, true] {
        let before_pick = renderer.as_mut().map(|(gpu, r)| rgba(&mut w, gpu, r));
        let (patch, projected) =
            shared::review(&mut w, case, undo, next.take(), dir.path(), |ws| {
                preview(ws, case, undo)
            });
        let before = renderer.as_mut().map(|(gpu, r)| rgba(&mut w, gpu, r));
        let written = shared::ReviewHost::publish(&mut w, dir.path(), patch);
        case.live(&w.state.workspace(), !undo, undo);
        let (_, actual) = observe(
            &w,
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
                "relay_client,Rune,{},{},undo={undo},permission=none,queued=true,loaded=true",
                case.width, case.inspect
            );
        }
        if let (Some(old), Some((gpu, r))) = (before, renderer.as_mut()) {
            let new = rgba(&mut w, gpu, r);
            let differences = |a: &[u8], b: &[u8]| {
                assert_eq!(a.len(), 800 * 600 * 4);
                assert_eq!(a.len(), b.len());
                a.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(b.as_chunks::<4>().0)
                    .enumerate()
                    .filter(|(i, (a, b))| i / 800 > 130 && i % 800 < case.width as usize && a != b)
                    .count()
            };
            let pick_changes = differences(&before_pick.unwrap(), &old);
            eprintln!(
                "visible_pixels,Rune,{},{},undo={undo},pick_changes={pick_changes}",
                case.width, case.inspect
            );
            assert_eq!(pick_changes, 0, "picking changed the visible list");
            let changed = differences(&old, &new);
            eprintln!(
                "relay_pixels,Rune,{},{},undo={undo},changed={changed}",
                case.width, case.inspect
            );
            assert_eq!(changed > 0, case.width < 280);
        }
        if undo {
            focused(&w);
            break;
        }
        assert!(w.state.workspace_mut().trace_view("sidebar", case.inspect));
        let field = rect_of(&w, |el| el.role == "textbox");
        click_at(&mut w, field);
        focused(&w);
        let start = Instant::now();
        w.key(KeyEvent {
            key: Key::Text("b".into()),
            mods: Mods::default(),
        });
        settle(&mut w);
        assert_eq!(w.state.workspace_mut().take_outbox(), [expected(
            "set_search",
            "query",
            "b"
        )]);
        w.update(|ui, _| feed(&mut ui.workspace_mut(), "b", "fake"));
        settle(&mut w);
        focused(&w);
        let row = rect_of(&w, |el| el.text.as_deref() == Some("Bea"));
        click_at(&mut w, row);
        assert_eq!(w.state.workspace_mut().take_outbox(), [expected(
            "select_chat",
            "id",
            "b"
        )]);
        w.update(|ui, _| feed(&mut ui.workspace_mut(), "b", "b"));
        settle(&mut w);
        eprintln!(
            "relay_input,Rune,{},{},settled_us={}",
            case.width,
            case.inspect,
            start.elapsed().as_micros()
        );
        assert_eq!(
            w.state
                .workspace()
                .slot("sidebar")
                .unwrap()
                .view_history()
                .next()
                .is_some(),
            case.inspect
        );
        case.live(&w.state.workspace(), true, true);
        observe(&w, case, "work", true, false);
        click_at(&mut w, field);
        focused(&w);
    }
    shared::restored(dir.path());
    w.key(KeyEvent {
        key: Key::Backspace,
        mods: Mods::default(),
    });
    settle(&mut w);
    assert_eq!(w.state.workspace_mut().take_outbox(), [expected(
        "set_search",
        "query",
        ""
    )]);
    w.update(|ui, _| feed(&mut ui.workspace_mut(), "", "b"));
    settle(&mut w);
    let focused = advance(&mut w);
    click_at(&mut w, [700., 500., 1., 1.]);
    assert!(w.state.workspace_mut().trace_view("sidebar", case.inspect));
    w.pointer_leave();
    settle(&mut w);
    let blur = advance(&mut w);
    eprintln!(
        "relay_motion,Rune,{},{},untouched={untouched},focused={focused},after_blur={blur}",
        case.width, case.inspect
    );
    assert!(
        !w.elements()
            .iter()
            .any(|el| el.focused && el.role == "textbox")
    );
    let commits = w.stats.commits;
    let builds = w.state.workspace().views_run();
    for _ in 0..8 {
        assert!(!w.update_if(|ui, tx| poll(ui, 0.125, tx)));
    }
    assert_eq!(advance(&mut w), 0);
    assert_eq!(w.stats.commits, commits);
    assert_eq!(w.state.workspace().views_run(), builds);
    assert_eq!(w.wake_deadline(), None);
    peer.finish();
    eprintln!(
        "relay_idle,Rune,{},{},polls=8,frames=8,animating=0,commits=0,views=0,deadline=none",
        case.width, case.inspect
    );
}

// Count frame calls that report ongoing animation, independently of commits.
fn advance(w: &mut Runtime<Ui>) -> usize {
    (0..8).filter(|_| w.frame(0.125)).count()
}

#[test]
fn relay_workload() {
    let gpu = std::env::var_os("MOONFRAME_RELAY_PIXELS").map(|_| Gpu::headless());
    for width in [260, 280, 320] {
        for inspect in [false, true] {
            run(Case { width, inspect }, gpu.as_ref());
        }
    }
}

impl shared::ReviewHost for Runtime<Ui> {
    fn rendered(&mut self, edited: bool) -> shared::MountedRows {
        let elements = self.elements();
        shared::mounted_rows("Rune", self.stats.commits, edited, |text| {
            elements
                .iter()
                .filter(|el| el.text.as_deref() == Some(text) && el.opacity > 0. && !el.exiting)
                .map(|el| {
                    assert_eq!(el.visible, el.rect);
                    el.rect
                })
                .collect()
        })
    }

    fn update_peer(&mut self, change: impl FnOnce(&mut Workspace)) {
        change(&mut self.state.workspace_mut());
    }

    fn publish(&mut self, root: &std::path::Path, patch: shared::Approved) -> shared::Written {
        let w = self;
        let (send, wakes) = mpsc::channel();
        w.state.watching = Some(
            watch::watching(
                &w.state,
                Arc::new(move || {
                    let _ = send.send(());
                }),
            )
            .unwrap(),
        );
        let written = patch.write(root);
        let watcher = w.state.watching.as_mut().unwrap();
        watcher.wait_for_full(&wakes);
        watcher.stop();
        let commits = w.stats.commits;
        w.frame(FRAME);
        assert!(w.stats.commits > commits);
        settle(w);
        w.state.watching = None;
        written
    }

    fn decide(review: moonframe_core::Data, accept: bool) -> bool {
        let dir = shared::transfer::dialog();
        let ui = Ui::open(dir.path().to_owned(), None);
        ui.workspace_mut().set_host("review", review.clone());
        let mut w = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
        w.on_key = Some(on_key);
        settle(&mut w);
        let elements = w.elements();
        shared::transfer::verify_summary(&review, |label| {
            elements
                .iter()
                .filter(|el| {
                    el.text.as_deref() == Some(label)
                        && el.visible == el.rect
                        && el.opacity > 0.
                        && !el.exiting
                        && el.rect[2] > 0.
                })
                .map(|el| el.rect[1] + el.rect[3] / 2.)
                .collect()
        });
        let caption = if accept {
            review.get("approve").unwrap().as_str().unwrap()
        } else {
            "Reject"
        };
        let button = rect_of(&w, |el| {
            el.text.as_deref() == Some(caption) && el.visible == el.rect
        });
        click_at(&mut w, button);
        shared::transfer::decision(&w.state.workspace())
    }
}

#[test]
fn private_layout_transfer() {
    let dir = shared::project(260);
    shared::transfer::mount(dir.path());
    let ui = Ui::open(dir.path().to_owned(), None);
    feed(&mut ui.workspace_mut(), "", "fake");
    let mut w = Runtime::new(ui, view, (1000., 600.), Env::new(true, 1.));
    w.poll = Some(poll);
    settle(&mut w);
    shared::transfer_review(&mut w, dir.path(), preview);
    assert!(!w.state.workspace().has_outgoing());
}

impl shared::explorer::ExplorerHost for Runtime<Ui> {
    fn read<R>(&mut self, f: impl FnOnce(&Workspace) -> R) -> R {
        f(&self.state.workspace())
    }

    fn mutate(&mut self, f: impl FnOnce(&mut Workspace)) {
        self.update(|ui, _| f(&mut ui.workspace_mut()));
        settle(self);
    }

    fn publish(
        &mut self,
        root: &std::path::Path,
        approved: moonframe_providers::window_agent::review::ApprovedReview,
    ) {
        let (send, wakes) = mpsc::channel();
        self.state.watching = Some(
            watch::watching(
                &self.state,
                Arc::new(move || {
                    let _ = send.send(());
                }),
            )
            .unwrap(),
        );
        shared::explorer::publish_approved(root, approved);
        let watcher = self.state.watching.as_mut().unwrap();
        watcher.wait_for_full(&wakes);
        watcher.stop();
        let commits = self.stats.commits;
        self.frame(FRAME);
        assert!(self.stats.commits > commits);
        settle(self);
        self.state.watching = None;
    }

    fn decide(review: moonframe_core::Data, accept: bool) -> bool {
        <Self as shared::ReviewHost>::decide(review, accept)
    }

    fn detail_visible(&mut self, label: &str) -> bool {
        self.elements().iter().any(|el| {
            el.text.as_deref() == Some(label)
                && el.rect[0] < 239.
                && el.visible == el.rect
                && el.opacity > 0.
                && !el.exiting
        })
    }
}

#[test]
fn reusable_explorer_threshold_review() {
    let dir = shared::explorer::project();
    let ui = Ui::open(dir.path().to_owned(), None);
    shared::explorer::feed(&mut ui.workspace_mut());
    let mut w = Runtime::new(ui, view, (800., 600.), Env::new(true, 1.));
    w.poll = Some(poll);
    settle(&mut w);
    shared::explorer::run_reusable_review(&mut w, dir.path());
}
