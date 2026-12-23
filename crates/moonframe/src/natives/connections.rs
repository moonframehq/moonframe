//! The `connections` provider: the questions that wait for a card in the
//! app's chat (`connect-card`), as `app.connections = { asks }`. Every mod
//! reads `app`, so it tells what is asked and never what is connected. Only
//! the mods in `[settings] askers` may answer, as an answer is the user's,
//! and only while no package has a hand in it
//! (`connection_access::may_answer`): else the app asks in its own dialog.

use {
    crate::{Data, Handle, Native},
    moonframe_connections::{Cards, Connections, Open, State, Watching, shared},
    serde::Deserialize,
    serde_json::json,
    std::{collections::BTreeSet, path::Path, sync::mpsc, thread},
};

pub(super) fn native() -> Box<dyn Native> {
    Box::new(Asks {
        connections: shared().clone(),
        settings: crate::connection_access::show_connections,
        trusts: crate::connection_access::may_answer,
        askers: BTreeSet::new(),
        kept: None,
    })
}

struct Asks {
    connections: Connections,
    /// Opens Settings at the connections.
    settings: fn() -> Result<(), String>,
    /// Whether a mod may answer as this provider, in its folder, says.
    trusts: fn(&Path, &str) -> bool,
    askers: BTreeSet<String>,
    /// While both are kept, questions come as cards and changes wake the
    /// thread that publishes them, which ends with the second.
    kept: Option<(Cards, Watching)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Message {
    // keep-sorted start
    Answer { ask: u64, yes: bool },
    Settings(bool),
    // keep-sorted end
}

impl Native for Asks {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        let settings = host.settings();
        if let Some(Data::List(askers)) = settings.get("askers") {
            self.askers = askers
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .filter(|name| (self.trusts)(host.dir(), name))
                .collect();
        }
        // With nobody to show a card, the app asks in its dialog.
        if self.askers.is_empty() {
            host.publish_json(&json!({ "asks": [] }));
            return Ok(());
        }
        let (wake, woken) = mpsc::channel();
        let _ = wake.send(());
        let watching = self.connections.watch(move || {
            let _ = wake.send(());
        });
        let (connections, on) = (self.connections.clone(), host.clone());
        thread::Builder::new()
            .name("connections".to_owned())
            .spawn(move || {
                let mut last = None;
                while woken.recv().is_ok() {
                    while woken.try_recv().is_ok() {}
                    let now = asks(&connections);
                    if last.as_ref() != Some(&now) {
                        on.publish_json(&now);
                        last = Some(now);
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        self.kept = Some((self.connections.cards(), watching));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The host's own news.
        if from.is_empty() {
            return;
        }
        let sender = moonframe_core::agent_mod(from);
        if !self.askers.contains(sender) {
            // Not a failure of the provider's: that would take the card away.
            tracing::warn!("connections: {sender} may not answer for the user");
            return;
        }
        // Again, as a package may have come since the card did. Whoever
        // waits hears that nobody will answer, and is asked about in the
        // dialog next.
        if !(self.trusts)(host.dir(), sender) {
            tracing::warn!("connections: a package changes what {sender} draws, so the app asks");
            self.askers.clear();
            self.kept = None;
            host.publish_json(&json!({ "asks": [] }));
            return;
        }
        let done = serde_json::from_value::<Message>(moonframe_providers::to_json(&message))
            .map_err(|error| error.to_string())
            .and_then(|message| match message {
                Message::Answer { ask, yes } => {
                    // One already answered, in another window, is no error.
                    self.connections.answer(ask, yes);
                    Ok(())
                },
                Message::Settings(true) => (self.settings)(),
                Message::Settings(false) => Ok(()),
            });
        if let Err(error) = done {
            tracing::warn!("connections: {error}");
        }
    }
}

fn asks(connections: &Connections) -> serde_json::Value {
    let open = connections.open();
    // The services are asked only while a card shows.
    let listed = if open.is_empty() {
        Vec::new()
    } else {
        connections.list()
    };
    let another = |ask: &Open| {
        let asked = &ask.question;
        listed.iter().any(|listed| {
            listed.connections.iter().flatten().any(|other| {
                other.kind == asked.kind
                    && other.state == State::Available
                    && (&listed.service, &other.id) != (&asked.service, &asked.id)
            })
        })
    };
    let asks: Vec<_> = open
        .iter()
        .map(|ask| {
            json!({
                "id": ask.number,
                "title": ask.question.title,
                "icon": ask.question.icon,
                "color": ask.question.color,
                "promise": ask.question.promise,
                "others": another(ask),
            })
        })
        .collect();
    json!({ "asks": asks })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_connections::{Act, Connection, Question, Service, Who},
        moonframe_providers::Event,
        std::{
            path::Path,
            sync::{Arc, Mutex},
            time::Duration,
        },
    };

    struct Two;

    impl Service for Two {
        fn connections(&self) -> Result<Vec<Connection>, String> {
            Ok(vec![
                Connection::new("mac", "calendar", "This Mac's calendars"),
                Connection::new("link", "calendar", "Calendar link"),
            ])
        }

        fn act(&self, _: &str, _: Act) -> Result<(), String> {
            Ok(())
        }
    }

    /// Waits for what the provider's thread publishes.
    fn until(seen: &Mutex<Vec<Data>>, done: impl Fn(&[Data]) -> bool) -> Data {
        for _ in 0..500 {
            let shown: Vec<Data> = seen
                .lock()
                .unwrap()
                .last()
                .and_then(|data| match data.get("asks") {
                    Some(Data::List(asks)) => Some(asks.to_vec()),
                    _ => None,
                })
                .unwrap_or_default();
            if done(&shown) {
                return shown.first().cloned().unwrap_or(Data::Nil);
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("still waiting: {:?}", seen.lock().unwrap());
    }

    type Seen = Arc<Mutex<Vec<Data>>>;

    /// A provider that names the shell, what it publishes, and how often it
    /// failed.
    fn provider(
        connections: &Connections,
        trusts: fn(&Path, &str) -> bool,
    ) -> (Asks, Handle, Seen, Arc<Mutex<u32>>) {
        let seen = Seen::default();
        let failed = Arc::new(Mutex::new(0));
        let (publishes, fails) = (Arc::clone(&seen), Arc::clone(&failed));
        let settings = Data::map([("askers", Data::List(vec!["shell".into()]))]);
        let host = Handle::new(
            "connections",
            Path::new("."),
            settings,
            Arc::new(move |event| match event {
                Event::Published { data, .. } => publishes.lock().unwrap().push(data),
                Event::Newest { newest, .. } => {
                    publishes.lock().unwrap().extend(newest.take());
                },
                Event::Failed { .. } => *fails.lock().unwrap() += 1,
                _ => {},
            }),
        );
        let mut asks = Asks {
            connections: connections.clone(),
            settings: || Ok(()),
            trusts,
            askers: BTreeSet::new(),
            kept: None,
        };
        asks.start(&host).unwrap();
        (asks, host, seen, failed)
    }

    fn ask(connections: &Connections) -> thread::JoinHandle<Result<bool, String>> {
        let asked = connections.clone();
        thread::spawn(move || {
            asked.ask(&Question {
                service: "calendars".to_owned(),
                id: "mac".to_owned(),
                kind: "calendar".to_owned(),
                title: "This Mac's calendars".to_owned(),
                icon: "calendar-days".to_owned(),
                color: None,
                what: "your calendars".to_owned(),
                promise: String::new(),
                who: Who::Agents,
            })
        })
    }

    fn yes(card: &Data) -> Data {
        let number = card.get("id").cloned().unwrap();
        Data::map([("answer", Data::map([("ask", number), ("yes", true.into())]))])
    }

    #[test]
    fn only_an_asker_answers_a_card_and_the_agent_hears_it() {
        let connections = Connections::default();
        let _two = connections.add("calendars", Two);
        let (mut asks, host, seen, failed) = provider(&connections, |_, _| true);
        let waits = ask(&connections);
        let card = until(&seen, |asks| asks.len() == 1);
        assert_eq!(card.get("others"), Some(&true.into()));
        // A window an agent wrote may draw the card too; its click is nothing.
        for from in ["window-7", "window-7/connect-card#c", "shell-2"] {
            asks.receive(&host, from, yes(&card));
        }
        assert_eq!((*failed.lock().unwrap(), connections.open().len()), (0, 1));
        asks.receive(&host, "shell/simple-chat/agent-chat#1", yes(&card));
        assert_eq!(waits.join().unwrap(), Ok(true));
        until(&seen, <[Data]>::is_empty);
    }

    #[test]
    fn where_a_package_has_a_hand_in_it_the_dialog_asks() {
        let connections = Connections::default();
        connections.ask_through(|_| Ok(false));
        let (_asks, ..) = provider(&connections, |_, _| false);
        assert_eq!(ask(&connections).join().unwrap(), Ok(false));

        // One that came while the card showed: its yes is not the user's.
        let (mut asks, host, seen, _) = provider(&connections, |_, _| true);
        let waits = ask(&connections);
        let card = until(&seen, |asks| asks.len() == 1);
        asks.trusts = |_, _| false;
        asks.receive(&host, "shell", yes(&card));
        assert!(waits.join().unwrap().is_err());
        until(&seen, <[Data]>::is_empty);
        assert_eq!(ask(&connections).join().unwrap(), Ok(false));
    }
}
