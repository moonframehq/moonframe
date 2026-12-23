//! No native window or live providers.
#![allow(clippy::unwrap_used)]
use {
    super::{budget::LIMIT, *},
    crate::{
        poll, provider_events,
        tests::{FRAME, folder, open, shows},
    },
    moonframe_core::{Command, Request},
    moonframe_providers::{Handle, Newest, Publish, latest::Latest},
    std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const VIEW: &str = r#"return mod {
    view = function(_, app) return ui.text { tostring(app.feed or "empty") } end
}"#;

fn stale() -> Event {
    Event::Newest {
        provider: "feed".into(),
        newest: Newest::default(),
    }
}

fn publication(i: i64) -> Event {
    Event::Published {
        provider: "feed".into(),
        data: Data::Integer(i),
    }
}

#[test]
fn unchanged_slice_still_schedules_backlog_then_rests() {
    let dir = folder(VIEW);
    let mut window = open(dir.path());
    window.poll = Some(poll);
    window.frame(FRAME);
    let (wake, wakes) = mpsc::channel();
    let (notify, events) = provider_events(Arc::new(move || wake.send(()).unwrap()));
    window.state.events = Some(events);
    for _ in 0..LIMIT {
        notify(stale());
    }
    notify(publication(1));
    // Simulate a platform that folded all producer wakes into one.
    assert!(wakes.try_iter().count() > 0);
    let before = window.state.workspace().views_run();
    window.frame(FRAME);
    assert_eq!(window.state.workspace().views_run(), before);
    assert!(shows(&window, "empty"));
    assert!(window.wake_deadline().is_some());
    for _ in 0..LIMIT {
        if window.wake_deadline().is_none() {
            break;
        }
        window.frame(FRAME);
    }
    assert!(shows(&window, "1"));
    assert_eq!(window.wake_deadline(), None);
    assert!(wakes.try_recv().is_err());

    // An arrival after the empty check has its own wake. Closing the
    // channel leaves that last value readable and no deadline behind.
    notify(publication(2));
    drop(notify);
    wakes.try_recv().unwrap();
    window.frame(FRAME);
    assert!(shows(&window, "2"));
    assert_eq!(window.wake_deadline(), None);
    assert!(!window.update_if(|ui, tx| poll(ui, 0., tx)));
}

#[test]
fn queued_click_lands_while_publications_are_still_pending() {
    let dir = folder(
        r#"return mod {
        init = function() return { label = "click" } end,
        update = function(state, msg) state.label = msg end,
        view = function(state, app)
            return ui.column {
                ui.button { state.label, msg = "clicked" },
                ui.text { tostring(app.feed or 0) },
            }
        end
    }"#,
    );
    let mut window = open(dir.path());
    window.poll = Some(poll);
    let [x, y, w, h] = window
        .elements()
        .iter()
        .find(|element| element.text.as_deref() == Some("click"))
        .unwrap()
        .rect;
    let (send, events) = mpsc::channel();
    window.state.events = Some(events);
    for i in 1..=LIMIT * 8 {
        send.send(publication(i.try_into().unwrap())).unwrap();
    }
    drop(send);
    window.pointer_down(x + w / 2., y + h / 2.);
    window.pointer_up(x + w / 2., y + h / 2.);
    window.frame(FRAME);
    window.frame(FRAME);
    assert!(shows(&window, "clicked"));
    assert!(window.state.pending_event.is_some());
    assert!(window.wake_deadline().is_some());
}

#[test]
fn sustained_replies_preserve_effects_and_commands_across_slices() {
    let dir = folder(
        r#"return mod {
        update = function(state, msg)
            return state, {
                { to = "provider:ack", msg = msg },
                { to = "app:command", msg = "minimize" }
            }
        end,
        view = function() return ui.text { "ok" } end
    }"#,
    );
    let mut ui = Ui::open(dir.path(), None);
    let (send, events) = mpsc::channel();
    ui.events = Some(events);
    let mut sent = 0;
    let mut received = 0;
    let mut turn = || {
        assert!(ui.take_events());
        let effects = ui.shared.workspace_mut().take_outbox();
        let commands = ui.shared.workspace_mut().take_requests();
        assert!((1..=LIMIT).contains(&effects.len()));
        assert_eq!(commands.len(), effects.len());
        for ((target, owner, data), (from, request)) in effects.into_iter().zip(commands) {
            assert_eq!((target.as_str(), owner.as_str()), ("ack", "shell"));
            assert_eq!(data, Data::Integer(received));
            assert_eq!(from, "shell");
            assert!(matches!(request, Request::Command(Command::Minimize)));
            received += 1;
        }
        ui.pending_event.is_some()
    };
    for _ in 0..12 {
        for _ in 0..=LIMIT {
            send.send(Event::Sent {
                provider: "feed".into(),
                to: "shell".into(),
                msg: Data::Integer(sent),
                origin: None,
            })
            .unwrap();
            sent += 1;
        }
        assert!(turn());
    }
    drop(send);
    while turn() {}
    assert_eq!(received, sent);
    assert!(!ui.take_events());
}

#[test]
fn deferred_mailbox_accepts_replacement_or_cancellation_at_delivery() {
    for cancel in [false, true] {
        let dir = folder(VIEW);
        let mut ui = Ui::open(dir.path(), None);
        let (notify, events) = provider_events(Arc::new(|| {}));
        ui.events = Some(events);
        for _ in 0..LIMIT {
            notify(stale());
        }
        let feed = Handle::with_publish("feed", dir.path(), Data::Nil, notify, Publish::Latest);
        let (sent, published) = mpsc::channel();
        let worker = Latest::start(
            "feed",
            "first",
            |name, _, _| Some(Data::from(name)),
            move |value, revision| {
                let stamp = revision.stamp();
                feed.publish_revision(value, revision);
                sent.send(stamp).unwrap();
            },
        )
        .unwrap();
        let wait = || published.recv_timeout(Duration::from_secs(5)).unwrap();
        wait();
        assert!(!ui.take_events());
        assert!(ui.pending_event.is_some());
        worker.trigger().update(|value| *value = "second");
        let stamp = wait();
        let _keep_alive = (!cancel).then_some(worker);
        let mut changed = false;
        while ui.pending_event.is_some() {
            changed |= ui.take_events();
        }
        assert_eq!(changed, !cancel);
        assert_eq!(
            ui.workspace().host_revision("feed"),
            (!cancel).then_some(stamp)
        );
        assert_eq!(
            ui.workspace().host_value("feed").cloned(),
            (!cancel).then(|| Data::from("second"))
        );
    }
}

#[test]
#[ignore = "headless provider drain replay"]
fn replay() {
    const COUNT: i64 = 2048;
    let dir = folder(VIEW);
    for bounded in [false, true, false, true] {
        let mut ui = Ui::open(dir.path(), None);
        let (send, events) = mpsc::channel();
        for i in 1..=COUNT {
            send.send(publication(i)).unwrap();
        }
        drop(send);
        ui.events = Some(events);
        let mut times = Vec::new();
        loop {
            let start = Instant::now();
            if bounded {
                assert!(ui.take_events());
            } else {
                // Previous collect-then-apply path, same workspace and event handling.
                let all: Vec<_> = ui.events.as_ref().unwrap().try_iter().collect();
                let mut captured = false;
                for event in all {
                    ui.apply_event(event, &mut captured);
                }
            }
            times.push(start.elapsed());
            if ui.pending_event.is_none() {
                break;
            }
        }
        assert_eq!(
            ui.workspace().host_value("feed"),
            Some(&Data::Integer(COUNT))
        );
        let first = times[0];
        times.sort_unstable();
        eprintln!(
            "bounded={bounded} events={COUNT} turns={} first={first:?} p95={:?} max={:?} total={:?}",
            times.len(),
            times[(times.len() - 1) * 95 / 100],
            times.last().unwrap(),
            times.iter().sum::<Duration>()
        );
    }
}

#[test]
fn causal_pass_follows_provider_delivery_and_inspection_stays_idle() {
    use moonframe_core::{ActionPermission, ActionScope, SHELL, causal::Renderer};
    let dir = folder(VIEW);
    let mut window = open(dir.path());
    window.poll = Some(poll);
    window.frame(FRAME);
    assert!(window.state.shared.workspace_mut().trace_view(SHELL, true));
    let (wake, wakes) = mpsc::channel();
    let (notify, events) = provider_events(Arc::new(move || wake.send(()).unwrap()));
    window.state.events = Some(events);
    notify(publication(9));
    wakes.recv_timeout(Duration::from_secs(2)).unwrap();
    window.frame(FRAME);
    assert!(shows(&window, "9"));
    let read = ActionScope {
        namespace: None,
        permission: ActionPermission::Read,
    };
    let before = window.state.workspace().views_run();
    {
        let ws = window.state.workspace();
        let rev = ws.view_actions(SHELL, read).unwrap().revision;
        assert!(matches!(
            ws.causal_construction(SHELL, read, &rev),
            Ok(Some((Renderer::Rune, _)))
        ));
        assert!(ws.causal_history(SHELL, read, &rev).unwrap().is_some());
    }
    assert_eq!(window.state.workspace().views_run(), before);
    assert_eq!(window.wake_deadline(), None);
    assert!(wakes.try_recv().is_err());
}
