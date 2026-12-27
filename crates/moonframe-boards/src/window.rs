//! Who shows which board, in this app. Each window is sent the board it asks
//! for, then every change to it. One thread waits for each board on show; it
//! sleeps until there is a change.

use {
    crate::desk::Desk,
    moonframe_core::{Data, agent_mod},
    moonframe_providers::{Editable, Handle, from_json, native::Origin},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        path::Path,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicU64, Ordering},
        },
    },
};

/// Views at once: past them the oldest hears no more.
const VIEWS: usize = 64;
/// Items in one message, under the values one may hold.
const PART: usize = 400;
/// Threads in one, each with all that is said in it.
const TALK: usize = 15;

/// Whether `name` is the window of a chat: `window-` and its number.
pub(crate) fn is(name: &str) -> bool {
    name.strip_prefix("window-").is_some_and(|number| {
        (1..=9).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Whether the mod `name` is the one its chat wrote, in the user's folder: a
/// package they installed may bring a mod with that name.
pub(crate) fn is_own(app: Option<&Editable>, name: &str) -> bool {
    let user = app.and_then(|app| {
        let layer = app.layers.iter().rev().find(|(role, _)| role == "user");
        layer.map(|(_, folder)| folder.as_path())
    });
    is(name)
        && user.is_some_and(|user: &Path| user.join("mods").join(name).join("main.luau").is_file())
}

#[derive(Clone, Debug, PartialEq)]
struct View {
    from: String,
    origin: Origin,
    board: String,
}

#[derive(Default)]
struct Shown {
    views: Vec<View>,
    /// Boards a thread waits for, and the token that ends its wait.
    waited: BTreeMap<String, String>,
    /// What each view asked for last and does not show yet: one that asks
    /// for another board, or leaves, wants no answer to that any more.
    wanted: Vec<(String, Origin, Turn)>,
    turns: u64,
}

/// One time a view asked for a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turn(u64);

pub(crate) struct Views {
    host: Handle,
    desk: Arc<Desk>,
    shown: Mutex<Shown>,
}

impl Views {
    pub(crate) fn new(host: Handle, desk: Arc<Desk>) -> Self {
        Self {
            host,
            desk,
            shown: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn send(&self, origin: Origin, to: &str, message: &Value) {
        match from_json(message) {
            Ok(message) => self.host.send_to_origin(origin, to, message),
            Err(error) => {
                tracing::warn!("boards: cannot tell {to}: {error}");
                let told = Data::map([
                    ("state", Data::from("unavailable")),
                    ("error", error.to_string().into()),
                ]);
                self.host
                    .send_to_origin(origin, to, Data::map([("board", told)]));
            },
        }
    }

    /// `from` asks for another board: what it showed, or asked for before,
    /// is over.
    pub(crate) fn turn(&self, from: &str, origin: Origin) -> Turn {
        let mut shown = self.lock();
        let idle = shown.leave(from, origin);
        shown.turns += 1;
        let turn = Turn(shown.turns);
        if shown.wanted.len() >= VIEWS {
            shown.wanted.remove(0);
        }
        shown.wanted.push((from.to_owned(), origin, turn));
        drop(shown);
        self.wake(&idle);
        turn
    }

    /// Tells `from` what became of the board it asked for in `turn`, unless
    /// it wants another by now.
    pub(crate) fn tell(&self, from: &str, origin: Origin, turn: Turn, message: &Value) {
        let shown = self.lock();
        if shown.wants(from, origin, turn) {
            self.send(origin, from, message);
        }
    }

    /// `from` shows `board` from now on, unless it wants another since `turn`.
    pub(crate) fn show(
        self: &Arc<Self>,
        from: &str,
        origin: Origin,
        turn: Turn,
        (board, chat): (&str, Option<&str>),
    ) -> Result<(), String> {
        // Held until it is told: a change that comes meanwhile is sent after.
        let mut shown = self.lock();
        if !shown.wants(from, origin, turn) {
            return Ok(());
        }
        let view = self.desk.done(&json!({ "ask": "view", "board": board }))?;
        let mut whole = self.desk.done(&json!({ "ask": "read", "board": board }))?;
        let revision = whole["revision"].as_u64().unwrap_or_default();
        whole["view"] = view["view"].clone();
        // So that it can say which of those who write are its own.
        whole["chat"] = chat.into();
        for part in parts(whole) {
            self.send(origin, from, &part);
        }
        if shown.views.len() >= VIEWS {
            shown.views.remove(0);
        }
        shown.views.push(View {
            from: from.to_owned(),
            origin,
            board: board.to_owned(),
        });
        shown.wanted.retain(|(.., wanted)| *wanted != turn);
        if !shown.waited.contains_key(board) {
            shown.waited.insert(board.to_owned(), token());
            let (views, name) = (Arc::clone(self), board.to_owned());
            let waits = std::thread::Builder::new()
                .name("boards".to_owned())
                .spawn(move || views.wait(&name, revision));
            if let Err(error) = waits {
                shown.waited.remove(board);
                return Err(format!("its changes can't be followed: {error}"));
            }
        }
        Ok(())
    }

    /// `from` shows none any more.
    pub(crate) fn leave(&self, from: &str, origin: Origin) {
        let idle = self.lock().leave(from, origin);
        self.wake(&idle);
    }

    /// The chat of `window` is gone: nothing in its window shows a board.
    pub(crate) fn end(&self, window: &str) {
        let is = |from: &str| agent_mod(from).split('#').next() == Some(window);
        let idle = self.lock().drop_views(|from, _| is(from));
        self.wake(&idle);
    }

    /// Nothing shows a board any more, and no thread waits for one.
    pub(crate) fn close(&self) {
        let idle = self.lock().drop_views(|_, _| true);
        self.wake(&idle);
    }

    /// Ends the waits for boards nothing shows. Not while [`Shown`] is held,
    /// which the threads that wake take.
    fn wake(&self, idle: &[String]) {
        for token in idle {
            self.desk.wake(token);
        }
    }

    /// The board `from` shows.
    pub(crate) fn board(&self, from: &str, origin: Origin) -> Option<String> {
        let shown = self.lock();
        let view = shown
            .views
            .iter()
            .find(|view| view.from == from && view.origin == origin);
        view.map(|view| view.board.clone())
    }

    /// The boards a thread waits for.
    #[cfg(all(test, unix))]
    pub(crate) fn waited(&self) -> Vec<String> {
        self.lock().waited.keys().cloned().collect()
    }

    /// Passes on each change to `board` until nothing shows it.
    fn wait(&self, board: &str, mut revision: u64) {
        loop {
            let Some(token) = self.lock().waited.get(board).cloned() else {
                return;
            };
            let news = self
                .desk
                .done(&json!({ "ask": "wait", "board": board, "since": revision, "token": token }));
            let mut shown = self.lock();
            let views: Vec<View> = shown
                .views
                .iter()
                .filter(|view| view.board == board)
                .cloned()
                .collect();
            let over = views.is_empty() || news.is_err();
            let parts = match news {
                // Woken, as nothing showed it; something may again by now.
                Ok(news) if news["revision"] == revision => Vec::new(),
                Ok(news) => {
                    revision = news["revision"].as_u64().unwrap_or(revision);
                    parts(news)
                },
                Err(error) => {
                    shown.views.retain(|view| view.board != board);
                    vec![
                        json!({ "board": { "id": board, "state": "unavailable", "error": error } }),
                    ]
                },
            };
            for view in &views {
                for part in &parts {
                    self.send(view.origin, &view.from, part);
                }
            }
            if over {
                shown.waited.remove(board);
                return;
            }
        }
    }
}

impl Shown {
    fn wants(&self, from: &str, origin: Origin, turn: Turn) -> bool {
        let asked = |(name, at, wanted): &(String, Origin, Turn)| {
            name == from && *at == origin && *wanted == turn
        };
        self.wanted.iter().any(asked)
    }

    fn leave(&mut self, from: &str, origin: Origin) -> Vec<String> {
        self.drop_views(|name, at| name == from && at == origin)
    }

    /// Forgets the views `which` says: the tokens of the waits for boards
    /// nothing shows now.
    fn drop_views(&mut self, which: impl Fn(&str, Origin) -> bool) -> Vec<String> {
        self.wanted
            .retain(|(from, origin, _)| !which(from, *origin));
        self.views.retain(|view| !which(&view.from, view.origin));
        let idle = |board: &str| self.views.iter().all(|view| view.board != board);
        self.waited
            .iter()
            .filter(|(board, _)| idle(board))
            .map(|(_, token)| token.clone())
            .collect()
    }
}

/// A name for a wait no other has, in any of the user's apps.
fn token() -> String {
    static WAITS: AtomicU64 = AtomicU64::new(0);
    let number = WAITS.fetch_add(1, Ordering::Relaxed);
    format!("{}-{number}", std::process::id())
}

/// What was read as messages of a size a window takes: the first says all but
/// the items past [`PART`], and each other one adds some, as a change does.
fn parts(mut read: Value) -> Vec<Value> {
    let items = match read["items"].take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    let threads = match read["threads"].take() {
        Value::Array(threads) => threads,
        _ => Vec::new(),
    };
    let mut chunks = items.chunks(PART);
    read["items"] = chunks.next().unwrap_or_default().into();
    read["state"] = "ready".into();
    let more = |items: &[Value], threads: &[Value]| {
        json!({ "board": {
            "id": read["id"], "state": "ready", "revision": read["revision"],
            "since": read["revision"], "items": items, "removed": [], "threads": threads,
        } })
    };
    let rest: Vec<Value> = chunks
        .map(|items| more(items, &[]))
        .chain(threads.chunks(TALK).map(|threads| more(&[], threads)))
        .collect();
    std::iter::once(json!({ "board": read }))
        .chain(rest)
        .collect()
}
