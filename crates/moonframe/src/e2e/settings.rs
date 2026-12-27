//! The Settings window, driven by clicks, over a service made up here: what
//! a switch, Connect and Disconnect ask of it, and its pages.

use {
    crate::settings_window::{Page, SettingsWindow},
    gpui_kit::{Modifiers, TestAppContext, VisualTestContext},
    moonframe_connections::{Act, Connection, Connections, Reader, Service, State, Who},
    moonframe_packages::paths::Folders,
    std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
};

/// Two accounts on a server, as an app with a backend of its own has them.
#[derive(Clone, Default)]
struct Server {
    asked: Arc<Mutex<Vec<(String, Act)>>>,
    /// Connected elsewhere, which it tells no one until it is asked.
    elsewhere: Arc<Mutex<Vec<&'static str>>>,
    /// Home mail connects, though the choice can't be saved, once this is on.
    unsaved: Arc<AtomicBool>,
    home: Arc<AtomicBool>,
}

impl Server {
    fn asked(&self) -> Vec<(String, Act)> {
        self.asked.lock().unwrap().clone()
    }
}

impl Service for Server {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let mut work = Connection::new("work", "mail", "Work mail");
        work.state = State::Connected;
        work.readers = vec![Reader {
            who: Who::Agents,
            allowed: true,
        }];
        let mut home = Connection::new("home", "mail", "Home mail");
        if self.home.load(Ordering::Acquire) {
            home.state = State::Connected;
        }
        let mut all = vec![work, home];
        all.extend(self.elsewhere.lock().unwrap().iter().map(|id| {
            let mut connection = Connection::new(id, "mail", id);
            connection.state = State::Connected;
            connection
        }));
        Ok(all)
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        self.asked.lock().unwrap().push((id.to_owned(), act));
        // Slower than the window draws, as a real one is: its buttons are
        // disabled until this answers.
        std::thread::sleep(Duration::from_millis(50));
        if id == "home" {
            self.home
                .store(self.unsaved.load(Ordering::Acquire), Ordering::Release);
            return Err("the server is away".to_owned());
        }
        Ok(())
    }
}

pub(super) fn until(
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&mut VisualTestContext) -> bool,
) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("still waiting: {what}");
}

/// Clicks `selector` once it is drawn.
fn click(cx: &mut VisualTestContext, selector: &'static str) {
    until(cx, selector, |cx| cx.debug_bounds(selector).is_some());
    let bounds = cx.debug_bounds(selector).unwrap();
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

/// Waits for the service's answer to have reached the page, whose buttons
/// take no click before that.
fn answered(cx: &mut VisualTestContext) {
    until(cx, "the answer", |cx| {
        cx.debug_bounds("connection-busy").is_none()
    });
}

#[gpui_kit::test]
fn an_account_is_switched_off_connected_and_disconnected(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("plugins.json");
    std::fs::write(&list, r#"{ "plugins": [] }"#).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(dir.path().to_owned()),
        profile: None,
        bundled: None,
    };
    let connections = Connections::default();
    let server = Server::default();
    let _added = connections.add("server", server.clone());
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        SettingsWindow::open(
            Page::Connections,
            None,
            connections,
            folders,
            Some(list),
            |opened, _| assert!(opened.is_some()),
            cx,
        );
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut cx = VisualTestContext::from_window(window, cx);
    let cx = &mut cx;

    // The first one shows; its switch asks the service, which decides.
    click(cx, "reader-0");
    let off = Act::Allow {
        who: Who::Agents,
        allowed: false,
    };
    until(cx, "the switch", |_| server.asked().len() == 1);
    assert_eq!(server.asked()[0], ("work".to_owned(), off));
    answered(cx);

    // Disconnecting asks first, and Cancel leaves it.
    click(cx, "disconnect");
    click(cx, "disconnect-no");
    click(cx, "disconnect");
    // Escape says no as well, and keeps the window.
    cx.simulate_keystrokes("escape");
    assert_eq!(server.asked().len(), 1);
    click(cx, "disconnect");
    click(cx, "disconnect-yes");
    until(cx, "disconnecting", |_| server.asked().len() == 2);
    assert_eq!(server.asked()[1], ("work".to_owned(), Act::Disconnect));
    answered(cx);

    // What is not connected is only where the user adds one. Add's button
    // ends where the rows' highlight does.
    assert!(cx.debug_bounds("connection-1").is_none());
    let row = cx.debug_bounds("connection-0").unwrap();
    assert_eq!(
        cx.debug_bounds("add-connection").unwrap().right(),
        row.right()
    );
    click(cx, "add-connection");
    // What fails says why.
    click(cx, "offered-0");
    until(cx, "the reason", |cx| {
        cx.debug_bounds("connection-problem").is_some()
    });
    assert_eq!(server.asked()[2], ("home".to_owned(), Act::Connect));
    // Escape goes back to the list, and keeps the window. The list is read
    // again: what changed meanwhile shows, though the service said nothing.
    answered(cx);
    server.elsewhere.lock().unwrap().push("second");
    cx.simulate_keystrokes("escape");
    until(cx, "what changed under Add", |cx| {
        cx.debug_bounds("connection-1").is_some()
    });
    // What could not be added is no trouble of the one that shows, though
    // it fails only once Add is left.
    assert!(cx.debug_bounds("connection-problem").is_none());
    click(cx, "add-connection");
    click(cx, "offered-0");
    cx.simulate_keystrokes("escape");
    until(cx, "asking again", |_| server.asked().len() == 4);
    answered(cx);
    assert!(cx.debug_bounds("reader-0").is_some());
    assert!(cx.debug_bounds("connection-problem").is_none());
    // What changed while another app was in front shows too.
    cx.deactivate_window();
    server.elsewhere.lock().unwrap().push("third");
    cx.update(|window, _| window.activate_window());
    until(cx, "what changed in another app", |cx| {
        cx.debug_bounds("connection-2").is_some()
    });
    // One that is added after all, but not saved, still says so.
    click(cx, "add-connection");
    server.unsaved.store(true, Ordering::Release);
    click(cx, "offered-0");
    until(cx, "adding it", |cx| cx.debug_bounds("offered-0").is_none());
    assert!(cx.debug_bounds("connection-problem").is_some());
    cx.simulate_keystrokes("escape");
    until(cx, "the list again", |cx| {
        cx.debug_bounds("connection-3").is_some()
    });

    #[cfg(not(feature = "sealed"))]
    {
        click(cx, "settings-Plugins");
        until(cx, "the plugins", |cx| {
            cx.debug_bounds("connection-0").is_none()
        });
        click(cx, "settings-Connections");
        until(cx, "the connections", |cx| {
            cx.debug_bounds("connection-0").is_some()
        });
    }
    #[cfg(feature = "sealed")]
    assert!(cx.debug_bounds("settings-Plugins").is_none());
    cx.simulate_keystrokes("escape");
    until(cx, "closing", |cx| cx.windows().is_empty());
}
