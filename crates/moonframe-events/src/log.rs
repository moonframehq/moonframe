//! What the app's own page of every event is shown, while it is on screen. It
//! reads on a thread of its own, so a long search holds up no follower.

use {
    crate::store::{Query, Store},
    moonframe_providers::{Handle, Origin, from_json},
    serde_json::{Value, json},
    std::{
        hash::{DefaultHasher, Hash, Hasher},
        path::PathBuf,
        sync::mpsc::{self, RecvTimeoutError},
        thread,
        time::{Duration, Instant},
    },
};

/// Between two looks for news, however fast events come.
const PACE: Duration = Duration::from_millis(250);
/// Events shown at first, and at most: with the streams and followers beside
/// them they are within what a message to a mod may hold.
const FEW: i64 = 200;
const MOST: i64 = 1000;
/// Days drawn at most: no event is kept for longer.
const MOST_DAYS: i64 = 30;
/// Bytes of what is looked for.
const MAX_FIND: usize = 256;
/// Pages shown at once, one for each window.
const MAX_PAGES: usize = 16;

pub(crate) enum Look {
    /// The page `to` shows what `Value` asks for, or nothing more (`false`).
    Show(Origin, String, Value),
    /// An event was published, or a follower dealt with one.
    News,
    /// A window closed, or one page in it.
    Gone(Origin, Option<String>),
}

/// One that shows the log, and what it asked for.
pub(crate) struct Page {
    origin: Origin,
    to: String,
    query: Query,
    /// To be told again.
    due: bool,
    /// What it was told last, by its hash: the same again would only have it
    /// draw again.
    told: Option<u64>,
}

/// The thread that reads for the pages.
pub(crate) struct Log {
    looks: mpsc::Sender<Look>,
    thread: thread::JoinHandle<Vec<Page>>,
}

impl Log {
    /// Reads the file `file` for `pages` and those that ask, until it ends.
    pub(crate) fn start(host: &Handle, file: PathBuf, mut pages: Vec<Page>) -> Option<Self> {
        let (looks, inbox) = mpsc::channel();
        let host = host.clone();
        for page in &mut pages {
            (page.due, page.told) = (true, None);
        }
        if !pages.is_empty() {
            // So that it does not wait to be asked.
            let _ = looks.send(Look::News);
        }
        let thread = thread::Builder::new()
            .name("events-log".to_owned())
            .spawn(move || run(&host, &file, &inbox, pages))
            .map_err(|error| tracing::warn!("cannot show the events: {error}"))
            .ok()?;
        Some(Self { looks, thread })
    }

    pub(crate) fn look(&self, look: Look) {
        let _ = self.looks.send(look);
    }

    /// The pages it still showed.
    pub(crate) fn end(self) -> Vec<Page> {
        drop(self.looks);
        self.thread.join().unwrap_or_default()
    }
}

fn run(
    host: &Handle,
    file: &std::path::Path,
    inbox: &mpsc::Receiver<Look>,
    mut pages: Vec<Page>,
) -> Vec<Page> {
    let mut store = None;
    // When to look for news that came.
    let mut news: Option<Instant> = None;
    let mut looked = None;
    loop {
        let first = match news {
            Some(at) => inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let first = match first {
            Ok(look) => Some(look),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return pages,
        };
        // Of what was typed meanwhile only the last is looked for.
        for look in first.into_iter().chain(inbox.try_iter()) {
            if matches!(look, Look::News) {
                news = news.or_else(|| {
                    let now = Instant::now();
                    Some(looked.map_or(now, |looked: Instant| now.max(looked + PACE)))
                });
                continue;
            }
            heard(&mut pages, look);
        }
        if pages.is_empty() {
            (news, store) = (None, None);
            continue;
        }
        if news.is_some_and(|at| at <= Instant::now()) {
            (news, looked) = (None, Some(Instant::now()));
            pages.iter_mut().for_each(|page| page.due = true);
        }
        for page in pages.iter_mut().filter(|page| page.due) {
            page.due = false;
            let log = read(&mut store, file, &page.query);
            let hash = Some(hash(&log));
            if page.told == hash {
                continue;
            }
            page.told = hash;
            let told = shown(json!({ "log": log }));
            match from_json(&told) {
                Ok(told) => host.send_to_origin(page.origin, &page.to, told),
                Err(problem) => {
                    tracing::warn!("cannot show the events: {problem}");
                    let error = shown(json!({ "log": { "error": problem.to_string() } }));
                    if let Ok(error) = from_json(&error) {
                        host.send_to_origin(page.origin, &page.to, error);
                    }
                },
            }
        }
    }
}

/// Of what `log` shows: when it was read, and the days up to then, is no news.
fn hash(log: &Value) -> u64 {
    let mut hasher = DefaultHasher::new();
    for (key, value) in log.as_object().into_iter().flatten() {
        key.hash(&mut hasher);
        // JSON of its own, for the map that draws it.
        let flow = value.as_str().filter(|_| key == "flow");
        let flow = flow.and_then(|flow| serde_json::from_str::<Value>(flow).ok());
        let Some(mut flow) = flow else {
            value.hash(&mut hasher);
            continue;
        };
        for time in ["at", "from"] {
            flow[time].take();
        }
        flow.hash(&mut hasher);
    }
    hasher.finish()
}

/// `message` for the page alone: the app hands it on only while that is still
/// one of its own, as another mod may take the name.
fn shown(message: Value) -> Value {
    json!({ "app": true, "msg": message })
}

fn heard(pages: &mut Vec<Page>, look: Look) {
    let (origin, to, asked) = match look {
        Look::Show(origin, to, asked) => (origin, to, asked),
        Look::Gone(origin, page) => {
            pages.retain(|one| {
                one.origin != origin || page.as_ref().is_some_and(|page| *page != one.to)
            });
            return;
        },
        Look::News => return,
    };
    pages.retain(|one| one.origin != origin || one.to != to);
    if !asked.is_object() {
        return;
    }
    if pages.len() >= MAX_PAGES {
        pages.remove(0);
    }
    let query = query(&asked);
    pages.push(Page {
        origin,
        to,
        query,
        due: true,
        told: None,
    });
}

fn query(asked: &Value) -> Query {
    let find = asked["find"].as_str().unwrap_or_default();
    let open = &asked["open"];
    Query {
        find: find[..find.floor_char_boundary(MAX_FIND)].to_owned(),
        stream: asked["stream"].as_str().map(str::to_owned),
        flow: asked["flow"].as_i64().map(|days| days.clamp(1, MOST_DAYS)),
        limit: asked["limit"].as_i64().unwrap_or(FEW).clamp(1, MOST),
        open: open["stream"]
            .as_str()
            .zip(open["seq"].as_i64())
            .map(|(stream, seq)| (stream.to_owned(), seq)),
    }
}

fn read(store: &mut Option<Store>, file: &std::path::Path, query: &Query) -> Value {
    if store.is_none() {
        match Store::peek(file) {
            Ok(found) => *store = found,
            Err(error) => return json!({ "error": error }),
        }
    }
    let Some(open) = store else {
        return json!({ "events": [], "streams": [], "more": false });
    };
    open.log(query).unwrap_or_else(|error| {
        // Opened anew the next time.
        *store = None;
        json!({ "error": error })
    })
}
