use {
    super::*,
    crate::{events::Event, sample::Sample},
    chrono::Weekday,
    moonframe_providers::Event as Said,
    std::{
        path::Path,
        sync::{
            Mutex,
            atomic::{AtomicU32, Ordering},
        },
    },
};

struct Desk {
    worker: Worker,
    inbox: mpsc::Receiver<Job>,
    said: Arc<Mutex<Vec<(String, Data)>>>,
    asked: Arc<Mutex<Vec<Who>>>,
    /// How often Settings was told to look again.
    told: Arc<AtomicU32>,
    /// About whom questions were taken back.
    taken: Arc<Mutex<Vec<Option<Who>>>>,
    _dir: tempfile::TempDir,
}

/// A worker whose user answers `yes` to everything.
fn desk(source: Box<dyn Source>, yes: bool) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let said = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&said);
    let host = Handle::new(
        "calendars",
        Path::new("."),
        Data::Nil,
        Arc::new(move |event| match event {
            Said::Sent { to, msg, .. } => heard.lock().unwrap().push((to, msg)),
            Said::Published { .. } => panic!("events are never shared with every mod"),
            _ => {},
        }),
    );
    let asked = Arc::new(Mutex::new(Vec::new()));
    let questions = Arc::clone(&asked);
    let ask: AskUser = Arc::new(move |who, _| {
        questions.lock().unwrap().push(who.clone());
        Ok(yes)
    });
    let told = Arc::new(AtomicU32::new(0));
    let tells = Arc::clone(&told);
    let tell = Box::new(move || {
        tells.fetch_add(1, Ordering::SeqCst);
    });
    let (jobs, inbox) = mpsc::channel();
    let consent = Consent::read(
        dir.path().join("calendars.json"),
        Box::new(|name| Some(name.to_owned())),
    );
    let taken = Arc::new(Mutex::new(Vec::new()));
    let takes = Arc::clone(&taken);
    let withdraw = Box::new(move |who: Option<&Who>| takes.lock().unwrap().push(who.cloned()));
    Desk {
        worker: Worker::new(host, jobs, source, consent, ask, withdraw, tell),
        taken,
        told,
        inbox,
        said,
        asked,
        _dir: dir,
    }
}

impl Desk {
    fn hear(&mut self, from: &str, msg: Message) {
        self.worker.take(Job::Heard {
            from: from.to_owned(),
            origin: Origin::default(),
            msg,
        });
    }

    fn show(&mut self, from: &str) {
        self.hear(from, Message {
            show: Some(Ask::default()),
            ..Message::default()
        });
    }

    /// Takes the user's answer.
    fn answer(&mut self) {
        let job = self.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
        self.worker.take(job);
    }

    /// The states `to` heard since last asked.
    fn states(&self, to: &str) -> Vec<String> {
        let mut said = self.said.lock().unwrap();
        let (own, rest) = said.drain(..).partition(|(name, _)| name == to);
        *said = rest;
        let own: Vec<(String, Data)> = own;
        own.iter()
            .map(|(_, msg)| match msg.get("calendar").unwrap().get("state") {
                Some(Data::String(state)) => state.to_string(),
                other => panic!("{other:?}"),
            })
            .collect()
    }
}

const WINDOW: &str = "window-7#shown";

#[test]
fn a_mod_reads_once_the_user_allows_it_and_no_other_does() {
    let mut desk = desk(Box::new(Sample), true);
    desk.show(WINDOW);
    assert_eq!(desk.states(WINDOW), ["asking"]);
    desk.answer();
    assert_eq!(desk.states(WINDOW), ["ready"]);
    // Asked once: the next look, and another part of the mod, need no dialog.
    desk.show("window-7#shown/calendar-window#c");
    assert_eq!(desk.states("window-7#shown/calendar-window#c"), ["ready"]);
    desk.show("window-8#shown");
    assert_eq!(desk.states("window-8#shown"), ["asking"]);
    desk.answer();
    let asked = desk.asked.lock().unwrap().clone();
    assert_eq!(asked, [
        Who::Mod("window-7".to_owned()),
        Who::Mod("window-8".to_owned())
    ]);
}

#[test]
fn a_refused_mod_hears_nothing_and_does_not_nag() {
    let mut desk = desk(Box::new(Sample), false);
    desk.show(WINDOW);
    desk.answer();
    assert_eq!(desk.states(WINDOW), ["asking", "refused"]);
    desk.show(WINDOW);
    desk.hear(WINDOW, Message {
        again: true,
        ..Message::default()
    });
    assert_eq!(desk.states(WINDOW), ["refused", "refused"]);
    assert_eq!(desk.asked.lock().unwrap().len(), 1);
}

#[test]
fn an_agent_waits_for_the_users_answer() {
    for yes in [true, false] {
        let mut desk = desk(Box::new(Sample), yes);
        let (reply, told) = mpsc::channel();
        let search = Search {
            from: today().checked_sub_days(chrono::Days::new(7)),
            days: Some(21),
            words: Some("SWIMMING pool".to_owned()),
        };
        desk.worker
            .take(Job::Tool(Tool::CalendarEvents(search), reply));
        assert!(told.try_recv().is_err(), "nothing before the answer");
        desk.answer();
        let told = told.recv().unwrap();
        assert_eq!(told.is_ok(), yes);
        if let Ok(told) = told {
            let told: serde_json::Value = serde_json::from_str(&told).unwrap();
            assert_eq!(told["events"].as_array().unwrap().len(), 1);
        }
        // Letting agents read lets no mod.
        desk.show(WINDOW);
        assert_eq!(desk.states(WINDOW), ["asking"]);
    }
}

#[test]
fn sharing_stops_for_windows_that_show_and_for_agents() {
    let mut desk = desk(Box::new(Sample), true);
    desk.show(WINDOW);
    desk.answer();
    desk.states(WINDOW);
    let (reply, told) = mpsc::channel();
    desk.worker
        .take(Job::Tool(Tool::CalendarStopSharing {}, reply));
    assert!(told.recv().unwrap().is_ok());
    assert_eq!(desk.states(WINDOW), ["refused"]);
    desk.worker.take(Job::Changed);
    assert!(desk.states(WINDOW).is_empty());
}

#[test]
fn settings_turns_readers_off_and_on_and_disconnects() {
    let mut desk = desk(Box::new(Sample), true);
    assert_eq!(desk.worker.connection().state, State::Available);
    desk.show(WINDOW);
    desk.answer();
    desk.states(WINDOW);
    assert_eq!(desk.worker.connection().state, State::Connected);
    let act = |desk: &mut Desk, act: Act| {
        let before = desk.told.load(Ordering::SeqCst);
        let (reply, done) = mpsc::channel();
        desk.worker.take(Job::Act(act, reply));
        done.recv().unwrap().unwrap();
        assert!(desk.told.load(Ordering::SeqCst) > before, "Settings heard");
    };
    let window = |allowed| Act::Allow {
        who: Who::Mod("window-7".to_owned()).into(),
        allowed,
    };
    act(&mut desk, window(false));
    assert_eq!(desk.states(WINDOW), ["off"]);
    // Off stays off without a new question, and its row stays to undo it.
    desk.show(WINDOW);
    assert_eq!(desk.states(WINDOW), ["off"]);
    // Nor can the window, or an agent, clear that no and ask afresh.
    desk.hear(WINDOW, Message {
        stop: true,
        ..Message::default()
    });
    let (reply, stopped) = mpsc::channel();
    let tool = Tool::CalendarStopSharing {};
    desk.worker.take(Job::Tool(tool, reply));
    stopped.recv().unwrap().unwrap();
    desk.hear(WINDOW, Message {
        show: Some(Ask::default()),
        again: true,
        ..Message::default()
    });
    assert_eq!(desk.states(WINDOW), ["off"]);
    assert_eq!(desk.asked.lock().unwrap().len(), 1);
    assert_eq!(desk.worker.connection().readers.len(), 1);
    act(&mut desk, window(true));
    assert_eq!(desk.states(WINDOW), ["ready"]);

    // An agent turned off is told so, and nobody is asked.
    let agents = Act::Allow {
        who: Who::Agents.into(),
        allowed: false,
    };
    act(&mut desk, agents);
    let (reply, told) = mpsc::channel();
    let tool = Tool::CalendarEvents(Search::default());
    desk.worker.take(Job::Tool(tool, reply));
    assert!(told.recv().unwrap().unwrap_err().contains("Settings"));
    assert_eq!(desk.asked.lock().unwrap().len(), 1);

    act(&mut desk, Act::Connect);
    assert!(desk.worker.consent.allows(&Who::Agents));
    act(&mut desk, Act::Disconnect);
    assert_eq!(desk.worker.connection().state, State::Available);
    assert_eq!(desk.states(WINDOW), ["refused"]);
}

#[test]
fn a_yes_that_comes_after_settings_said_otherwise_counts_for_nothing() {
    let settle = |desk: &mut Desk, act: Act| {
        let (reply, done) = mpsc::channel();
        desk.worker.take(Job::Act(act, reply));
        done.recv().unwrap().unwrap();
    };
    let off = |who: Who| Act::Allow {
        who: who.into(),
        allowed: false,
    };
    // The window: its question is open while the user turns it off.
    let mut desk = desk(Box::new(Sample), true);
    desk.show(WINDOW);
    let window = Who::sender(WINDOW);
    settle(&mut desk, off(window.clone()));
    desk.answer();
    assert!(!desk.worker.consent.allows(&window) && desk.worker.consent.is_off(&window));
    assert_eq!(desk.states(WINDOW), ["asking", "off"]);

    // The agents: the card goes, and the one that waits hears no.
    for act in [Act::Disconnect, off(Who::Agents)] {
        let (reply, told) = mpsc::channel();
        let tool = Tool::CalendarEvents(Search::default());
        desk.worker.take(Job::Tool(tool, reply));
        settle(&mut desk, act);
        assert!(told.recv().unwrap().is_err());
        desk.answer();
        assert!(!desk.worker.consent.allows(&Who::Agents));
    }
    let taken = desk.taken.lock().unwrap().clone();
    assert_eq!(taken, [Some(window), None, Some(Who::Agents)]);

    // A window that asked before Settings turned it on is not asked about.
    settle(&mut desk, Act::Disconnect);
    desk.show(WINDOW);
    let on = Act::Allow {
        who: Who::sender(WINDOW).into(),
        allowed: true,
    };
    settle(&mut desk, on);
    assert_eq!(desk.states(WINDOW).last().unwrap(), "ready");
    desk.answer();
    assert!(desk.worker.asking.is_empty() && desk.worker.consent.allows(&Who::sender(WINDOW)));
}

#[test]
fn a_window_that_asks_and_stops_in_turn_gets_one_question_and_its_no_counts() {
    let mut desk = desk(Box::new(Sample), false);
    for _ in 0..5 {
        desk.show(WINDOW);
        desk.hear(WINDOW, Message {
            stop: true,
            ..Message::default()
        });
    }
    desk.show(WINDOW);
    assert!(desk.worker.asking.len() <= 2, "one shown, one that waits");
    // The no to the one on the screen, though the window took it back.
    desk.answer();
    assert_eq!(desk.asked.lock().unwrap().len(), 1);
    assert!(desk.worker.asking.is_empty());
    assert_eq!(desk.states(WINDOW).last().unwrap(), "refused");
    desk.hear(WINDOW, Message {
        again: true,
        ..Message::default()
    });
    assert_eq!(desk.asked.lock().unwrap().len(), 1, "not again at once");
}

#[test]
fn a_provider_that_stops_takes_its_questions_with_it() {
    let mut idle = desk(Box::new(Sample), true);
    idle.worker.take(Job::Quit);
    assert!(idle.taken.lock().unwrap().is_empty(), "it asked nothing");

    let mut desk = desk(Box::new(Sample), true);
    let (reply, told) = mpsc::channel();
    let tool = Tool::CalendarEvents(Search::default());
    desk.worker.take(Job::Tool(tool, reply));
    let settled = Arc::clone(&desk.worker.asking[0].settled);
    let (jobs, inbox) = mpsc::channel();
    jobs.send(Job::Quit).unwrap();
    desk.worker.run(&inbox);
    assert!(settled.load(Ordering::SeqCst));
    assert_eq!(*desk.taken.lock().unwrap(), [None]);
    assert!(told.recv().unwrap().is_err());
}

/// One more event each time it is told of a change.
struct Growing(Arc<AtomicU32>);

impl Source for Growing {
    fn access(&self) -> Result<(), String> {
        Ok(())
    }

    fn events(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Event>, String> {
        let mut events = Sample.events(from, to)?;
        events.truncate(self.0.load(Ordering::SeqCst) as usize);
        Ok(events)
    }

    fn week_starts(&self) -> Weekday {
        Weekday::Mon
    }
}

#[test]
fn a_change_reaches_a_mod_only_when_its_days_differ() {
    let count = Arc::new(AtomicU32::new(1));
    let mut desk = desk(Box::new(Growing(Arc::clone(&count))), true);
    desk.show(WINDOW);
    desk.answer();
    desk.states(WINDOW);
    desk.worker.take(Job::Changed);
    assert!(desk.states(WINDOW).is_empty(), "nothing it shows changed");
    count.store(2, Ordering::SeqCst);
    desk.worker.take(Job::Changed);
    assert_eq!(desk.states(WINDOW), ["ready"]);
    desk.hear(WINDOW, Message {
        stop: true,
        ..Message::default()
    });
    count.store(3, Ordering::SeqCst);
    desk.worker.take(Job::Changed);
    assert!(desk.states(WINDOW).is_empty(), "it stopped");
}

/// A view over ten thousand events, printed for the pull request:
/// `cargo test --release -p moonframe-calendars busy -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn a_busy_calendar_takes_this_long() {
    struct Busy;
    impl Source for Busy {
        fn access(&self) -> Result<(), String> {
            Ok(())
        }

        fn events(&self, from: NaiveDate, _: NaiveDate) -> Result<Vec<Event>, String> {
            let one = Sample.events(NaiveDate::MIN, NaiveDate::MAX)?.remove(0);
            Ok((0..10_000)
                .map(|n| {
                    let start = from.and_time(NaiveTime::MIN) + chrono::Duration::minutes(n * 4);
                    Event {
                        id: n.to_string(),
                        start,
                        end: start + chrono::Duration::minutes(30),
                        ..one.clone()
                    }
                })
                .collect())
        }

        fn week_starts(&self) -> Weekday {
            Weekday::Mon
        }
    }
    let desk = desk(Box::new(Busy), true);
    let started = std::time::Instant::now();
    for _ in 0..20 {
        desk.worker.look(&Ask::default()).unwrap();
    }
    println!(
        "{:?} a week of 10,000 events, off the main thread",
        started.elapsed() / 20
    );
}
