//! What agents said to each other, read by `moonkit-agent-talk` out of the
//! logs [`Logs`] finds. Kept apart from the sessions' times: a map that shows
//! no words has none read.

use {
    crate::logs::{App, Found, Logs, State, lines, side_by_side},
    moonkit_agent_talk::{self as talk, Event, Reader, Talk, Transcript},
    serde::Serialize,
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
        time::Duration,
    },
};

/// The most letters of what was typed that make a name.
const NAME: usize = 80;
/// What was heard is let go this often, and read again out of the logs that
/// still matter: they are few, and it would grow for as long as the app runs.
const AFRESH: i64 = 86_400_000;

/// One log, read on from where it was left.
struct Heard {
    reader: Reader,
    state: Option<State>,
    read: u64,
}

#[derive(Default)]
pub(crate) struct Said {
    logs: HashMap<PathBuf, Heard>,
    talk: Talk,
    /// When it began to listen, last.
    since: i64,
}

#[derive(Serialize)]
struct Written {
    from: i64,
    at: i64,
    #[serde(flatten)]
    transcript: Transcript,
}

pub(crate) struct Told {
    pub(crate) text: String,
    pub(crate) messages: usize,
    /// How long until the first of them is too old.
    pub(crate) lasts: Option<Duration>,
}

impl Said {
    /// Reads what was added to the logs changed since `from`.
    fn read(&mut self, logs: &Logs, from: i64) {
        let mut before = std::mem::take(&mut self.logs);
        let mut work = Vec::new();
        for Found {
            app, path, state, ..
        } in logs.find(from)
        {
            let app = match app {
                App::Claude => talk::App::Claude,
                App::Codex => talk::App::Codex,
                // Its log is not one Moonkit reads.
                App::Pi => continue,
            };
            let mut heard = before.remove(&path).unwrap_or_else(|| Heard {
                reader: Reader::new(app),
                state: None,
                read: 0,
            });
            if heard.state == Some(state) {
                self.logs.insert(path, heard);
                continue;
            }
            heard.state = Some(state);
            work.push((path, heard, app, Vec::new()));
        }
        // One too old by now is read whole if it goes on: what it said is
        // known by its id, and kept once.
        for (path, heard, _, events) in side_by_side(work, |(path, heard, app, events)| {
            go_on(path, heard, *app, events);
        }) {
            self.talk.extend(events);
            self.logs.insert(path, heard);
        }
    }

    /// What was said in the `days` before `now`, as JSON text.
    pub(crate) fn write(&mut self, logs: &mut Logs, now: i64, days: i64) -> Told {
        let from = now - days * 86_400_000;
        if now - self.since > AFRESH {
            *self = Self {
                since: now,
                ..Self::default()
            };
        }
        self.read(logs, from);
        logs.read(from);
        let mut transcript = self.talk.transcript();
        transcript.messages.retain(|message| message.at.0 >= from);
        let messages = transcript.messages.len();
        let first = transcript.messages.iter().map(|message| message.at.0).min();
        let lasts = first.and_then(|at| u64::try_from(at - from + 1).ok());
        keep_those_named(&mut transcript);
        name_the_others(&mut transcript, logs);
        let written = Written {
            from,
            at: now,
            transcript,
        };
        Told {
            text: serde_json::to_string(&written).unwrap_or_default(),
            messages,
            lasts: lasts.map(Duration::from_millis),
        }
    }
}

/// Few logs have a title: a chat without one is called by what the user typed
/// first, as on the map.
fn name_the_others(transcript: &mut Transcript, logs: &Logs) {
    let typed: HashMap<&str, &str> = logs
        .iter()
        .filter_map(|log| {
            let session = &log.session;
            let name = session.named.as_ref().or(session.typed.as_ref())?;
            Some((session.id.as_str(), name.as_str()))
        })
        .collect();
    for agent in &mut transcript.agents {
        if agent
            .name
            .as_ref()
            .is_none_or(|name| name.trim().is_empty())
            && let Some(name) = typed.get(agent.id.0.as_str())
        {
            agent.name = Some(name.chars().take(NAME).collect());
        }
    }
}

/// Leaves out the agents no message names, but for the parents of those.
fn keep_those_named(transcript: &mut Transcript) {
    use moonkit_agent_talk::{AgentId, Party};
    let parents: HashMap<&AgentId, &AgentId> = transcript
        .agents
        .iter()
        .filter_map(|agent| Some((&agent.id, agent.parent.as_ref()?)))
        .collect();
    let mut named = std::collections::HashSet::new();
    for message in &transcript.messages {
        for party in [&message.from, &message.to] {
            let Party::Agent(id) = party else {
                continue;
            };
            let mut next = Some(id);
            while let Some(id) = next
                && named.insert(id.clone())
            {
                next = parents.get(id).copied();
            }
        }
    }
    transcript.agents.retain(|agent| named.contains(&agent.id));
}

fn go_on(path: &Path, heard: &mut Heard, app: talk::App, events: &mut Vec<Event>) {
    let shorter = std::fs::metadata(path).is_ok_and(|about| about.len() < heard.read);
    if shorter {
        // Another file by the same name.
        heard.reader = Reader::new(app);
        heard.read = 0;
    }
    heard.read = lines(path, heard.read, |line| {
        events.extend(heard.reader.line(line));
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {super::*, serde_json::Value, std::fs};

    const AT: i64 = 1_798_000_000_000;

    fn line(minute: i64, id: &str, role: &str, text: &str) -> String {
        let at = chrono::DateTime::from_timestamp_millis(AT + minute * 60_000).unwrap();
        let stop = if role == "assistant" {
            r#","stop_reason":"end_turn""#
        } else {
            ""
        };
        format!(
            r#"{{"type":"{role}","uuid":"{id}","sessionId":"s","timestamp":"{}","cwd":"/code/app","message":{{"role":"{role}","content":[{{"type":"text","text":"{text}"}}]{stop}}}}}"#,
            at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        ) + "\n"
    }

    fn words(told: &Told) -> Vec<String> {
        let told: Value = serde_json::from_str(&told.text).unwrap();
        let messages = told["messages"].as_array().unwrap().iter();
        messages
            .map(|message| {
                message["words"]["said"]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn what_is_added_is_read_once() {
        let home = tempfile::tempdir().unwrap();
        let folder = |name: &str| home.path().join(name);
        let mut logs = Logs::at(home.path(), folder("claude"), folder("codex"), folder("pi"));
        let log = folder("claude/app/s.jsonl");
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        let first = line(0, "a", "user", "Is it done?");
        // The last line is still being written.
        let next = line(1, "b", "assistant", "Yes.");
        fs::write(&log, first.clone() + &next[..40]).unwrap();
        let mut said = Said::default();
        let tick = fs::metadata(&log).unwrap().modified().unwrap();
        let same_tick = || {
            let file = fs::File::options().write(true).open(&log).unwrap();
            file.set_modified(tick).unwrap();
        };
        // The files are of today, whatever their lines say.
        let now = AT + 3_600_000;
        assert_eq!(words(&said.write(&mut logs, now, 1)), ["Is it done?"]);
        fs::write(&log, first.clone() + &next).unwrap();
        // Two writes may fall in one tick of the file's clock.
        same_tick();
        let told = said.write(&mut logs, now, 1);
        assert_eq!(words(&told), ["Is it done?", "Yes."]);
        assert_eq!(told.messages, 2);
        // The first is of the last day until just after a day has passed.
        let lasts = i64::try_from(told.lasts.unwrap().as_millis()).unwrap();
        assert_eq!(said.write(&mut logs, now + lasts - 1, 1).messages, 2);
        assert_eq!(said.write(&mut logs, now + lasts, 1).messages, 1);
        let written: Value = serde_json::from_str(&told.text).unwrap();
        assert_eq!(written["agents"][0]["name"], "Is it done?");
        // Written anew, it is read anew, and says nothing twice.
        fs::write(&log, &first).unwrap();
        same_tick();
        assert_eq!(said.write(&mut logs, now, 1).messages, 2);
        // Two days on it is no longer of the last day.
        let later = said.write(&mut logs, now + 2 * 86_400_000, 1);
        assert_eq!(later.messages, 0);
        assert_eq!(later.lasts, None);
        assert!(!later.text.contains("/code/app"), "{}", later.text);
        // Nor is what a log that is gone said kept for as long as the app runs.
        fs::remove_file(&log).unwrap();
        said.write(&mut logs, now + 3 * 86_400_000 + 1, 1);
        assert!(said.talk.transcript().messages.is_empty() && said.logs.is_empty());
    }
}
