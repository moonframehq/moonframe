// Not all of `super`: GPUI has a `test` of its own.
use {
    super::{Act, Connection, Connections, ConnectionsPage, Key, State},
    gpui_kit::{AppContext as _, Entity, TestAppContext},
    moonframe_connections::Service,
    std::{
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        time::Duration,
    },
};

/// A service whose reads wait while the test holds `gate`.
#[derive(Clone)]
struct Gated {
    gate: Arc<Mutex<()>>,
    /// Held, what it takes on the disk is still being measured.
    archive: Arc<Mutex<()>>,
    has: Arc<Mutex<Result<Vec<Connection>, String>>>,
    fails: bool,
}

impl Gated {
    fn new(ids: &[&str]) -> Self {
        let has = ids.iter().map(|id| server(id, true)).collect();
        Self {
            gate: Arc::default(),
            archive: Arc::default(),
            has: Arc::new(Mutex::new(Ok(has))),
            fails: false,
        }
    }
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn server(id: &str, on: bool) -> Connection {
    let mut one = Connection::new(id, "mcp", id);
    one.state = State::Connected;
    one.on = Some(on);
    one
}

impl Service for Gated {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let _open = held(&self.gate);
        held(&self.has).clone()
    }

    fn act(&self, id: &str, act: Act) -> Result<(), String> {
        if self.fails {
            return Err("the server is away".to_owned());
        }
        let Act::Turn(on) = act else {
            return Err("it can only be turned".to_owned());
        };
        *held(&self.has) = Ok(vec![server(id, on)]);
        Ok(())
    }

    fn disk(&self, id: &str) -> Option<u64> {
        let _open = held(&self.archive);
        (id != "command").then_some(4_200_000_000)
    }
}

fn until(cx: &mut TestAppContext, what: &str, done: impl Fn(&mut TestAppContext) -> bool) {
    for _ in 0..500 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("still waiting: {what}");
}

fn page(cx: &mut TestAppContext, connections: &Connections) -> Entity<ConnectionsPage> {
    cx.executor().allow_parking();
    let page = cx.update(|cx| cx.new(|cx| ConnectionsPage::new(connections.clone(), false, cx)));
    page.update(cx, ConnectionsPage::enter);
    page
}

fn key(service: &str, id: &str) -> Option<Key> {
    Some((service.to_owned(), id.to_owned()))
}

#[gpui_kit::test]
fn a_slow_service_holds_up_only_its_own_rows(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let (slow, quick) = (Gated::new(&["mail"]), Gated::new(&["shop"]));
    let _slow = connections.add("slow", slow.clone());
    let _quick = connections.add("quick", quick);
    let waits = held(&slow.gate);
    let page = page(cx, &connections);
    until(cx, "the quick one", |cx| {
        page.read_with(cx, |page, _| page.listed.len() == 1)
    });
    page.read_with(cx, |page, _| {
        assert!(page.unanswered());
        // The first is not known yet: another would give way to it.
        assert_eq!(page.selected, None);
    });
    drop(waits);
    until(cx, "the slow one", |cx| {
        page.read_with(cx, |page, _| !page.unanswered())
    });
    page.read_with(cx, |page, _| {
        assert_eq!(page.selected, key("slow", "mail"));
        assert_eq!(page.listed[0].service, "slow");
    });
}

#[gpui_kit::test]
fn a_service_that_leaves_before_it_answers_is_not_waited_for(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let (slow, quick) = (Gated::new(&["mail"]), Gated::new(&["shop"]));
    let leaves = connections.add("slow", slow.clone());
    let _quick = connections.add("quick", quick);
    let waits = held(&slow.gate);
    let page = page(cx, &connections);
    until(cx, "the quick one", |cx| {
        page.read_with(cx, |page, _| page.listed.len() == 1)
    });
    drop(leaves);
    until(cx, "the first of what is left", |cx| {
        page.read_with(cx, |page, _| page.selected == key("quick", "shop"))
    });
    drop(waits);
}

#[gpui_kit::test]
fn a_switch_stays_where_it_was_put_until_the_service_is_read(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let servers = Gated::new(&["shop"]);
    let _added = connections.add("servers", servers.clone());
    let page = page(cx, &connections);
    let on = |page: &ConnectionsPage| page.shown().and_then(|shown| shown.on);
    until(cx, "the server", |cx| {
        page.read_with(cx, |page, _| on(page) == Some(true))
    });
    let waits = held(&servers.gate);
    page.update(cx, |page, cx| {
        page.act(Act::Turn(false), cx);
        assert_eq!(on(page), Some(false));
    });
    until(cx, "the act", |cx| page.read_with(cx, |page, _| !page.busy));
    page.read_with(cx, |page, _| assert_eq!(on(page), Some(false)));
    // What fails after it is no reason to put it back.
    page.update(cx, |page, cx| page.act(Act::Disconnect, cx));
    until(cx, "the failure", |cx| {
        page.read_with(cx, |page, _| page.problem.is_some())
    });
    page.read_with(cx, |page, _| assert_eq!(on(page), Some(false)));
    drop(waits);
    until(cx, "the read", |cx| {
        page.read_with(cx, |page, _| page.turned.is_none())
    });
    page.read_with(cx, |page, _| assert_eq!(on(page), Some(false)));
}

#[gpui_kit::test]
fn a_switch_that_fails_goes_back(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let servers = Gated {
        fails: true,
        ..Gated::new(&["shop"])
    };
    let _added = connections.add("servers", servers);
    let page = page(cx, &connections);
    until(cx, "the server", |cx| {
        page.read_with(cx, |page, _| page.shown().is_some())
    });
    page.update(cx, |page, cx| page.act(Act::Turn(false), cx));
    until(cx, "why it failed", |cx| {
        page.read_with(cx, |page, _| page.problem.is_some())
    });
    page.read_with(cx, |page, _| {
        assert_eq!(page.shown().and_then(|shown| shown.on), Some(true));
    });
}

#[gpui_kit::test]
fn the_selection_stays_while_its_service_cannot_be_read(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let (first, second) = (Gated::new(&["mail"]), Gated::new(&["one", "two"]));
    let _first = connections.add("first", first);
    let _second = connections.add("second", second.clone());
    let page = page(cx, &connections);
    until(cx, "both", |cx| {
        page.read_with(cx, |page, _| page.listed.len() == 2)
    });
    page.update(cx, |page, _| page.selected = key("second", "two"));
    let answers = |cx: &mut TestAppContext, has: Result<Vec<Connection>, String>| {
        *held(&second.has) = has.clone();
        page.update(cx, ConnectionsPage::read);
        until(cx, "the answer", |cx| {
            page.read_with(cx, |page, _| page.listed[1].connections == has)
        });
        page.read_with(cx, |page, _| page.selected.clone())
    };
    let away = answers(cx, Err("The keychain is locked.".to_owned()));
    assert_eq!(away, key("second", "two"));
    let back = answers(cx, Ok(vec![server("one", true), server("two", false)]));
    assert_eq!(back, key("second", "two"));
    // It is gone, not only out of reach.
    let gone = answers(cx, Ok(vec![server("one", true)]));
    assert_eq!(gone, key("first", "mail"));
}

#[gpui_kit::test]
fn a_connection_shows_before_what_it_takes_is_measured(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let mail = Gated::new(&["mail", "command"]);
    let _added = connections.add("mail", mail.clone());
    let waits = held(&mail.archive);
    let page = page(cx, &connections);
    until(cx, "the mail", |cx| {
        page.read_with(cx, |page, _| page.shown().is_some())
    });
    page.read_with(cx, |page, _| assert_eq!(page.disk_words(), "Measuring…"));
    drop(waits);
    until(cx, "what it takes", |cx| {
        page.read_with(cx, |page, _| page.disk_words() == "4.2 GB")
    });
    page.update(cx, |page, _| {
        page.selected = key("mail", "command");
        assert_eq!(page.disk_words(), "Not known");
    });
}

#[gpui_kit::test]
fn add_is_not_drawn_again_for_sizes_it_does_not_show(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let mail = Gated::new(&["mail"]);
    let _added = connections.add("mail", mail.clone());
    let waits = held(&mail.archive);
    let page = page(cx, &connections);
    page.update(cx, ConnectionsPage::enter_add);
    until(cx, "the mail", |cx| {
        page.read_with(cx, |page, _| {
            page.shown().is_some() && page.reading.is_empty()
        })
    });
    let drawn = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = drawn.clone();
    let _heard = cx.update(|cx| cx.observe(&page, move |_, _| counted.set(counted.get() + 1)));
    drop(waits);
    until(cx, "what it takes", |cx| {
        page.read_with(cx, |page, _| page.disk_words() == "4.2 GB")
    });
    cx.run_until_parked();
    assert_eq!(drawn.get(), 0);
}
