//! Real manifest -> Providers -> native receive -> Latest -> Newest -> Luau.
//! A test-only wake acknowledges receive completion without sleeps.
use {
    crate::{Accepted, Event, Handle, Native, Newest, Providers, latest::Latest},
    moonframe_core::{
        Action, ActionPermission, ActionScope, Data, SHELL, Workspace,
        causal::{Origin, Step},
    },
    std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    },
};

const READ: ActionScope<'static> = ActionScope {
    namespace: None,
    permission: ActionPermission::Read,
};
const WAIT: Duration = Duration::from_secs(5);
const SOURCE: &str = r#"return mod {
    subscribe = {"provider/feed"},
    init = function() return {private_count=0} end,
    update = function(s,m)
        s.private_count += 1
        if type(m) == "string" then return s, {{to="provider:feed",msg=m}} end
    end,
    view = function(s)
        return ui.button { tostring(s.private_count), msg="private_click",
            semantic={action="open", id="item"} }
    end,
}"#;

struct Feed {
    job: Option<Latest<Data>>,
    done: mpsc::Sender<()>,
    published: mpsc::Sender<()>,
}

impl Native for Feed {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let host = host.clone();
        let published = self.published.clone();
        self.job = Some(
            Latest::start(
                "feed",
                Data::Nil,
                |data, _, _| (!matches!(data, Data::Nil)).then_some(data),
                move |data, rev| {
                    host.publish_revision(data, rev);
                    let _ = published.send(());
                },
            )
            .map_err(|e| e.to_string())?,
        );
        Ok(())
    }

    fn receive(&mut self, host: &Handle, _: &str, msg: Data) {
        let trigger = self.job.as_ref().unwrap().trigger();
        match msg.as_str() {
            Some("skip") => {},
            Some("refresh") => trigger.invalidate(|v| *v = Data::from("refreshed")),
            _ => trigger.update(|v| *v = msg),
        }
        host.wake();
    }

    fn tick(&mut self, _: &Handle) {
        let _ = self.done.send(());
    }

    fn needs_tick(&self) -> bool {
        false
    }
}

struct Route {
    ws: Workspace,
    providers: Providers,
    events: mpsc::Receiver<Newest>,
    done: mpsc::Receiver<()>,
    published: mpsc::Receiver<()>,
    _dir: tempfile::TempDir,
}

impl Route {
    fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("main.luau"), SOURCE).unwrap();
        fs::create_dir_all(root.join("providers/feed")).unwrap();
        fs::write(
            root.join("providers/feed/provider.toml"),
            "kind='native'\npublish='latest'\n",
        )
        .unwrap();
        let mut ws = Workspace::open(root, false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(ws.trace_view(SHELL, true));
        let (tx, events) = mpsc::channel();
        let (ack, done) = mpsc::channel();
        let (sent, published) = mpsc::channel();
        let factory: crate::native::Factory = Arc::new(move || {
            Box::new(Feed {
                job: None,
                done: ack.clone(),
                published: sent.clone(),
            })
        });
        let providers = Providers::start_with(
            root.into(),
            root.join("build"),
            Arc::new(move |event| {
                if let Event::Newest { newest, .. } = event {
                    let _ = tx.send(newest);
                }
            }),
            crate::Natives::from([("feed".to_owned(), factory)]),
        );
        Self {
            ws,
            providers,
            events,
            done,
            published,
            _dir: dir,
        }
    }

    fn send(&mut self, msg: &str, window: Option<u64>) {
        self.ws.dispatch(SHELL, &Action::Send {
            to: None,
            msg: Data::from(msg),
        });
        let mut batch = self.ws.take_causal_outbox();
        let (key, owner, data, cause) = batch.next().unwrap();
        assert!(cause.is_some() && batch.next().is_none());
        self.providers
            .send_causal(&key, &owner, window, data, cause)
            .unwrap();
        self.done.recv_timeout(WAIT).unwrap();
        if msg != "skip" {
            self.published.recv_timeout(WAIT).unwrap();
        }
    }

    fn drain(&mut self, value: &str) -> Option<u64> {
        let mailbox = self.events.recv_timeout(WAIT).unwrap();
        let (data, source) = mailbox.take_causal().unwrap();
        assert!(mailbox.take_causal().is_none());
        assert_eq!(data.as_str(), Some(value));
        let input = source.unwrap().input;
        assert!(input.worker.is_some() && input.dispatch.is_some());
        Accepted::apply(source, &mut self.ws, "feed", data);
        let rev = self.ws.view_actions(SHELL, READ).unwrap().revision;
        let history = self.ws.causal_history(SHELL, READ, &rev).unwrap().unwrap();
        let [
            ..,
            Step::Update {
                origin: Origin::Provider(result),
                batch,
                ..
            },
            Step::Draw {
                batch: Some(b),
                revision: Some(current),
                ..
            },
        ] = history.steps.as_slice()
        else {
            panic!("{history:?}")
        };
        assert_eq!(b, batch);
        assert_eq!(current, &rev);
        assert_eq!(result.input, Some(input));
        result.request
    }
}

#[test]
fn accepted_request_is_the_exact_dispatch_and_queries_do_not_wake() {
    let mut route = Route::open();
    route.send("private_body", Some(7));
    let request = route.drain("private_body").unwrap();
    let ws = &route.ws;
    let before = ws.views_run();
    let rev = ws.view_actions(SHELL, READ).unwrap().revision;
    let history = ws.causal_history(SHELL, READ, &rev).unwrap().unwrap();
    assert!(matches!(history.steps.as_slice(), [
        Step::Update {id, origin: Origin::Control, ..},
        Step::Request {id: sent, origin: Origin::Update(parent)}, ..
    ] if id == parent && *sent == request));
    let mut report = serde_json::json!({"observed":{}});
    crate::window_agent::attach_timeline(&mut report, ws, SHELL, READ, &rev).unwrap();
    let steps = report["observed"]["timeline"]["steps"].as_array().unwrap();
    let sent = steps.iter().find(|s| s["stage"] == "request").unwrap();
    let answered = steps
        .iter()
        .find(|s| s["origin"]["kind"] == "provider")
        .unwrap();
    assert_eq!(answered["origin"]["request"], sent["id"]);
    assert_eq!(answered["origin"]["response"], "accepted");
    assert!(!report.to_string().contains("private"));
    assert_eq!(before, ws.views_run());
    assert!(route.events.try_recv().is_err() && route.done.try_recv().is_err());
    route.send("refresh", None);
    assert_eq!(route.drain("refreshed"), None);
}

#[test]
fn crossed_replaced_and_restarted_answers_never_borrow_a_request() {
    let mut route = Route::open();
    route.send("first", Some(7));
    route.send("skip", Some(8));
    assert_eq!(route.drain("first"), None);
    route.send("second", None);
    route.send("third", None);
    assert_eq!(route.drain("third"), None);
    assert!(route.events.try_recv().is_err());
    route.send("retired", None);
    let stale = route.events.recv_timeout(WAIT).unwrap();
    route.providers.restart("feed").unwrap();
    assert!(stale.take_causal().is_none());
    route.send("fresh", None);
    assert!(route.drain("fresh").is_some());
}

#[test]
fn incomplete_multiple_and_repeated_claims_fail_closed() {
    use super::Proof;
    let mut route = Route::open();
    route.ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: Data::from("test"),
    });
    let token = route.ws.outbox_cause(0).unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    for count in 0..=2 {
        let proof = Proof::new(token, &stop);
        let ticket = Some(Arc::downgrade(&proof));
        for _ in 0..count {
            let _ = Proof::claim(&ticket);
        }
        Proof::finish(&ticket);
        let other = Arc::new(std::sync::atomic::AtomicBool::new(false));
        assert!(Proof::take(&ticket, Some(&other)).is_none());
        assert_eq!(Proof::take(&ticket, Some(&stop)).is_some(), count == 1);
        assert!(Proof::take(&ticket, Some(&stop)).is_none());
    }
    let proof = Proof::new(token, &stop);
    let ticket = Proof::claim(&Some(Arc::downgrade(&proof)));
    assert!(Proof::take(&ticket, Some(&stop)).is_none());
    Proof::finish(&ticket);
    assert!(Proof::take(&ticket, Some(&stop)).is_none());
}

#[test]
#[ignore = "interleaved headless native provider round-trip cost"]
fn native_route_cost() {
    use std::time::Instant;
    let mut route = Route::open();
    let mut rounds = [Vec::new(), Vec::new(), Vec::new()];
    for round in 0..12 {
        for offset in 0..3 {
            let mode = (round + offset) % 3;
            route.ws.trace_view(SHELL, mode == 2);
            let start = Instant::now();
            for i in 0..100 {
                let value = if i % 2 == 0 {
                    "one"
                } else {
                    "two"
                };
                route.ws.dispatch(SHELL, &Action::Send {
                    to: None,
                    msg: Data::from(value),
                });
                if mode == 0 {
                    for (key, owner, message) in route.ws.take_outbox() {
                        route.providers.send(&key, &owner, message).unwrap();
                    }
                } else {
                    for (key, owner, message, cause) in route.ws.take_causal_outbox() {
                        assert_eq!(cause.is_some(), mode == 2);
                        route
                            .providers
                            .send_causal(&key, &owner, None, message, cause)
                            .unwrap();
                    }
                }
                route.done.recv_timeout(WAIT).unwrap();
                route.published.recv_timeout(WAIT).unwrap();
                let mailbox = route.events.recv_timeout(WAIT).unwrap();
                if mode == 0 {
                    let (data, input) = mailbox.take_with_input().unwrap();
                    route.ws.set_host_input("feed", data, input);
                } else {
                    let (data, source) = mailbox.take_causal().unwrap();
                    Accepted::apply(source, &mut route.ws, "feed", data);
                }
            }
            rounds[mode].push(start.elapsed().as_secs_f64() * 1e6 / 100.);
        }
    }
    for (name, mut times) in ["legacy", "off", "on"].into_iter().zip(rounds) {
        times.sort_by(f64::total_cmp);
        println!("native_round_trip_us {name} {:.2}", times[times.len() / 2]);
    }
}

#[test]
fn crossed_same_key_and_sequence_do_not_cross_window_or_trace_boundaries() {
    let mut left = Route::open();
    let mut right = Route::open();
    left.send("left", Some(1));
    right.send("right", Some(2));
    // Each manager has just dispatched sequence one. Deliver the second
    // result first and mirror the broadcast into the other workspace.
    let event = right.events.recv_timeout(WAIT).unwrap();
    let (value, source) = event.take_causal().unwrap();
    for (route, expected) in [(&mut left, false), (&mut right, true)] {
        Accepted::apply(source, &mut route.ws, "feed", value.clone());
        let revision = route.ws.view_actions(SHELL, READ).unwrap().revision;
        let history = route
            .ws
            .causal_history(SHELL, READ, &revision)
            .unwrap()
            .unwrap();
        let result = history
            .steps
            .iter()
            .find_map(|step| match step {
                Step::Update {
                    origin: Origin::Provider(result),
                    ..
                } => Some(result),
                _ => None,
            })
            .unwrap();
        assert_eq!(result.request.is_some(), expected);
    }
    assert!(left.ws.trace_view(SHELL, false));
    assert!(left.ws.trace_view(SHELL, true));
    assert_eq!(left.drain("left"), None);
}
