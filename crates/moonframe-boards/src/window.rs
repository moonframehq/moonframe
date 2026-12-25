//! Who shows which board, in this app. Each window is sent the board it asks
//! for, then every change to it. One thread waits for each board on show; it
//! sleeps until there is a change.

use {
    crate::desk::Desk,
    moonframe_core::{Data, agent_mod},
    moonframe_providers::{Editable, Handle, from_json, native::Origin},
    serde_json::{Value, json},
    std::{
        collections::BTreeSet,
        path::Path,
        sync::{Arc, Mutex, MutexGuard, PoisonError},
    },
};

/// Views at once: past them the oldest hears no more.
const VIEWS: usize = 64;
/// Items in one message, under the values one may hold.
const PART: usize = 400;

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
    /// Boards a thread waits for.
    waited: BTreeSet<String>,
}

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

    /// `from` shows `board` from now on, and no other.
    pub(crate) fn show(
        self: &Arc<Self>,
        from: &str,
        origin: Origin,
        board: &str,
    ) -> Result<(), String> {
        // Held until it is told: a change that comes meanwhile is sent after.
        let mut shown = self.lock();
        shown.leave(from, origin);
        let view = self.desk.done(&json!({ "ask": "view", "board": board }))?;
        let mut whole = self.desk.done(&json!({ "ask": "read", "board": board }))?;
        let revision = whole["revision"].as_u64().unwrap_or_default();
        whole["view"] = view["view"].clone();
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
        if shown.waited.insert(board.to_owned()) {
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
        self.lock().leave(from, origin);
    }

    /// The chat of `window` is gone: nothing in its window shows a board.
    pub(crate) fn end(&self, window: &str) {
        self.lock()
            .views
            .retain(|view| agent_mod(&view.from).split('#').next() != Some(window));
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

    /// Passes on each change to `board` until nothing shows it.
    fn wait(&self, board: &str, mut revision: u64) {
        loop {
            let news = self
                .desk
                .done(&json!({ "ask": "wait", "board": board, "since": revision }));
            let mut shown = self.lock();
            let views: Vec<View> = shown
                .views
                .iter()
                .filter(|view| view.board == board)
                .cloned()
                .collect();
            let over = views.is_empty() || news.is_err();
            let parts = match news {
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
    fn leave(&mut self, from: &str, origin: Origin) {
        self.views
            .retain(|view| view.from != from || view.origin != origin);
    }
}

/// What was read as messages of a size a window takes: the first says all but
/// the items past [`PART`], and each other one adds some, as a change does.
fn parts(mut read: Value) -> Vec<Value> {
    let items = match read["items"].take() {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    let mut chunks = items.chunks(PART);
    read["items"] = chunks.next().unwrap_or_default().into();
    read["state"] = "ready".into();
    let rest: Vec<Value> = chunks
        .map(|items| {
            json!({ "board": {
                "id": read["id"], "state": "ready", "revision": read["revision"],
                "since": read["revision"], "items": items, "removed": [],
            } })
        })
        .collect();
    std::iter::once(json!({ "board": read }))
        .chain(rest)
        .collect()
}
