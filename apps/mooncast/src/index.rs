//! The `index` provider: `app.index`, what the launcher searches. It runs on
//! a thread of its own, so typing never waits for it.
//!
//! Messages, from the shell only:
//! - `{ query = "saf" }` finds apps; `{ clips = "text" }` finds copied text
//! - `{ open = "/Applications/Safari.app" }` opens an app, by its id
//! - `{ copy = "text" }` or `{ copy_clip = id }` puts text on the clipboard
//! - `{ login = true }` or `false`: opens Mooncast at login, or not
//! - `{ shown = true }`: the launcher came up; looks at what runs now
//!
//! All of it is private: Moonframe keeps it from plugins.

use {
    crate::{
        apps::{Application, Apps, Found, Watch},
        clips::Clips,
        login,
        system::{self, Board},
    },
    moonframe::{Data, Handle, Native},
    serde_json::{Value, json},
    std::{
        collections::HashSet,
        sync::mpsc::{Receiver, TryRecvError, channel},
        thread,
        time::{Duration, Instant},
    },
};

/// How often the apps are looked for again, besides when their folders change:
/// some come from no folder there is to watch.
const RESCAN: Duration = Duration::from_secs(600);
/// How long after a change the apps are looked for: an install is many.
const SETTLE: Duration = Duration::from_millis(1500);
/// Icons made in one tick, so a search in between is answered soon.
const ICONS: usize = 6;

#[derive(Default)]
pub(crate) struct Index {
    apps: Apps,
    clips: Clips,
    board: Board,
    watch: Watch,
    /// The look for apps under way, on a thread of its own.
    scan: Option<Receiver<Option<Vec<Found>>>>,
    running: HashSet<String>,
    query: String,
    clip_query: String,
    login: bool,
    /// When to look for apps next.
    due: Option<Instant>,
    /// What was shared last: the same again is not, so nothing draws.
    shared: Value,
}

impl Native for Index {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        // Those of the last run show at once; what changed since follows.
        self.apps = Apps::new();
        self.board.read();
        self.share(host);
        self.scan(host);
        login::refresh();
        self.login = login::is_on();
        self.running = system::running(&self.apps.all);
        self.share(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        if let Some((text, from)) = self.board.read() {
            self.clips.add(text, from);
        }
        if self.watch.changed() {
            let soon = Instant::now() + SETTLE;
            self.due = Some(self.due.map_or(soon, |due| due.min(soon)));
        }
        self.found();
        if self.scan.is_none() && self.due.is_none_or(|due| due <= Instant::now()) {
            self.scan(host);
        }
        self.icons();
        self.share(host);
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // Only the launcher itself opens apps and reads the clipboard: a
        // plugin asks for neither.
        if from != "shell" {
            return;
        }
        let text = |key: &str| message.get(key).and_then(Data::as_str);
        if let Some(query) = text("query") {
            query.clone_into(&mut self.query);
        } else if let Some(query) = text("clips") {
            query.clone_into(&mut self.clip_query);
        } else if let Some(id) = text("open") {
            if let Some(app) = self.apps.get(id) {
                system::open(&app.found);
                self.apps.used(id, &self.query);
            }
        } else if let Some(text) = text("copy") {
            system::copy(text);
        } else if let Some(id) = message.get("copy_clip").and_then(Data::as_i64) {
            if let Some(text) = u64::try_from(id).ok().and_then(|id| self.clips.text(id)) {
                system::copy(text);
            }
        } else if let Some(on) = message.get("login").and_then(Data::as_bool) {
            login::set(on);
            self.login = login::is_on();
        } else if message.get("shown").is_some() {
            self.login = login::is_on();
            self.running = system::running(&self.apps.all);
        }
        self.share(host);
    }
}

impl Index {
    /// Looks for the apps on a thread of its own, so typing never waits.
    fn scan(&mut self, host: &Handle) {
        self.watch.follow(system::folders(), host);
        self.due = Some(Instant::now() + RESCAN);
        let (known, waker) = (self.apps.known(), host.clone());
        let (sender, scan) = channel();
        self.scan = Some(scan);
        thread::spawn(move || {
            let _ = sender.send(system::apps(&known));
            waker.wake();
        });
    }

    /// Takes what a look for apps found, once it is done. One that could not
    /// look leaves the apps as they are.
    fn found(&mut self) {
        let Some(scan) = &self.scan else {
            return;
        };
        match scan.try_recv() {
            Ok(Some(found)) => self.apps.update(found),
            Ok(None) | Err(TryRecvError::Disconnected) => {
                tracing::warn!("cannot look for the apps installed");
            },
            Err(TryRecvError::Empty) => return,
        }
        self.scan = None;
    }

    /// Makes a few of the icons still missing, those on show first.
    fn icons(&mut self) {
        let shown = self
            .apps
            .top()
            .into_iter()
            .chain(self.apps.find(&self.query))
            .map(|app| app.found.id.clone())
            .collect();
        self.apps.icons(&shown, ICONS);
    }

    fn share(&mut self, host: &Handle) {
        let rows = |found: Vec<&Application>| Apps::rows(&found, &self.running);
        let shared = json!({
            // Holds what was copied: no plugin gets any of this.
            "private": true,
            "query": self.query,
            "rows": rows(self.apps.find(&self.query)),
            "top": rows(self.apps.top()),
            "login": self.login,
            "apps": self.apps.all.len(),
            "clip_query": self.clip_query,
            "clips": self.clips.rows(&self.clip_query),
        });
        if shared != self.shared {
            host.publish_json(&shared);
            self.shared = shared;
        }
    }
}
