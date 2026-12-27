//! What a frame of Settings costs: the host's Connections page over 20
//! connected accounts, and each page Simple brings of what can be connected,
//! its view built again each frame from an MCP list that changed. Run in
//! release:
//!
//!   cargo test --release -p moonframe --all-features --lib e2e::settings_frame_bench -- --ignored --nocapture

use {
    super::*,
    crate::settings_window::{Page, SettingsWindow},
    moonframe_connections::{Act, Connection, Connections, Reader, Service, State, Who},
    moonframe_core::{Data, Roots},
    std::{
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, Instant},
    },
};

/// Simple's pages of what can be connected.
const PAGES: &[&str] = &["settings-connections"];

/// Odd, so that the next page starts on the other list.
const FRAMES: usize = 501;

/// Twenty accounts, and whether they were read.
struct Many(Arc<AtomicBool>);

impl Service for Many {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let one = |index| {
            let mut one =
                Connection::new(&format!("a{index}"), "mail", &format!("Account {index}"));
            one.state = State::Connected;
            one.readers = vec![Reader {
                who: Who::Agents,
                allowed: true,
            }];
            one
        };
        self.0.store(true, Ordering::Release);
        Ok((0..20).map(one).collect())
    }

    fn act(&self, _: &str, _: Act) -> Result<(), String> {
        Ok(())
    }
}

/// `app.mcp` with 20 servers, `active` of them on.
fn mcp(active: i64) -> Data {
    let server = |index: i64| {
        Data::map([
            ("name", format!("server-{index}").into()),
            ("kind", "http".into()),
            ("target", format!("https://{index}.example.com/mcp").into()),
            ("state", "ready".into()),
            ("enabled", (index < active).into()),
            ("added", false.into()),
            ("id", format!("server-{index}").into()),
            ("source", "Codex".into()),
        ])
    };
    Data::map([
        ("available", true.into()),
        ("sheprd", true.into()),
        ("active", Data::Integer(active)),
        ("servers", Data::List((0..20).map(server).collect())),
        ("presets", Data::List((20..30).map(server).collect())),
        ("imports", Data::List((30..35).map(server).collect())),
    ])
}

fn accounts() -> Data {
    let service = |name: &str| {
        Data::map([
            ("id", name.into()),
            ("name", name.into()),
            ("icon", "mail".into()),
            ("about", "Read your mail".into()),
            ("access", "It can read your mail".into()),
            (
                "methods",
                Data::List(vec![Data::map([("kind", "token".into())])]),
            ),
            ("auth", Data::map([("status", "signed_out".into())])),
        ])
    };
    Data::map([
        (
            "services",
            Data::List(["fastmail", "anthropic"].map(service).to_vec()),
        ),
        ("asks", Data::List(vec![])),
        ("grants", Data::List(vec![])),
        ("denied", Data::List(vec![])),
    ])
}

fn report(what: &str, mut frames: Vec<Duration>) {
    frames.sort();
    println!(
        "{what}: median {:?}, 95th {:?}",
        frames[frames.len() / 2],
        frames[frames.len() * 95 / 100]
    );
}

/// Each frame drawn whole; `changes` gives the page a new list for each.
fn frames(cx: &mut VisualTestContext, app: &Entity<MoonframeApp>, changes: bool) -> Vec<Duration> {
    let mut frame = |index: usize| {
        cx.update(|window, cx| {
            let data = changes.then(|| mcp((index % 2) as i64));
            let start = Instant::now();
            if let Some(data) = data {
                app.update(cx, |app, cx| {
                    assert!(app.workspace.set_host("mcp", data) > 0);
                    cx.notify();
                });
            }
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for index in 1..=21 {
        frame(index);
    }
    (0..FRAMES).map(frame).collect()
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_settings(cx: &mut TestAppContext) {
    // Settings reads its connections on a thread of its own.
    cx.executor().allow_parking();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let simple = ["app", "examples/projects", "apps/simple"].map(|folder| root.join(folder));
    let workspace = Workspace::open(Roots::new(simple), false);
    let window = open_with_root(
        cx,
        workspace,
        tempfile::tempdir().unwrap(),
        Registry::default(),
        Natives::default(),
        Root::new,
    );
    let (app, cx) = (window.app.clone(), window.cx);
    app.update(cx, |app, _| {
        app.workspace.set_host("accounts", accounts());
        app.workspace.set_host("mcp", mcp(0));
    });
    let connections = Connections::default();
    let asked = Arc::new(AtomicBool::new(false));
    let _added = connections.add("mail", Many(asked.clone()));
    let made = std::rc::Rc::new(std::cell::RefCell::new(None));
    let making = made.clone();
    let folders = Folders {
        builtin: root.join("app"),
        host: None,
        user: None,
        profile: None,
        bundled: None,
    };
    cx.update(|_, cx| {
        SettingsWindow::open(
            Page::Connections,
            Some(app.clone()),
            connections,
            folders,
            None,
            move |opened, _| *making.borrow_mut() = opened,
            cx,
        );
    });
    cx.run_until_parked();
    let (handle, settings) = made.take().unwrap();
    let mut cx = VisualTestContext::from_window(handle.into(), cx);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !asked.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "the accounts were not read");
        std::thread::sleep(Duration::from_millis(10));
    }
    // What was read reaches the page.
    std::thread::sleep(Duration::from_millis(200));
    cx.run_until_parked();
    // Release builds name no elements.
    if cfg!(debug_assertions) {
        assert!(cx.debug_bounds("reader-0").is_some());
    }
    report("Connections, 20 accounts", frames(&mut cx, &app, false));
    for page in PAGES {
        cx.update(|window, cx| {
            let page = Page::App((*page).into());
            settings
                .update(cx, |settings, cx| settings.show(page, window, cx))
                .unwrap();
        });
        cx.run_until_parked();
        report(page, frames(&mut cx, &app, true));
    }
}
