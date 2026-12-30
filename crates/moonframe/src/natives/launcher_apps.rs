//! Private launcher for Simple. The guarded activity only sees one page of
//! names and single-use handles. No launch target ever comes from Luau.

use {
    crate::{Data, Handle, Native},
    moonframe_providers::{Mods, from_json, to_json},
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        hash::{BuildHasher, RandomState},
    },
};

// keep-sorted start
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "macos", windows))]
mod programs;
mod rank;
#[cfg(test)]
mod tests;
// keep-sorted end

#[cfg(target_os = "linux")]
use linux as desktop;
#[cfg(any(target_os = "macos", windows))]
use programs as desktop;
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod desktop {
    use super::App;
    pub(super) fn discover() -> Result<Vec<App>, &'static str> {
        Err("App discovery is unavailable on this desktop.")
    }
    pub(super) fn launch(_: &App) -> bool {
        false
    }
}

const OWNER: &str = "launcher#shown";
const PAGE: usize = 8;
const STALE: &str = "Results changed. Refresh and choose the app again.";

pub(super) fn native() -> Box<dyn Native> {
    Box::new(Launcher::default())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    // keep-sorted start
    Clear {},
    Launch {
        token: String,
    },
    Pin {
        token: String,
    },
    Search {
        text: String,
        offset: usize,
        refresh: bool,
    },
    // keep-sorted end
}

struct App {
    // Desktop identifier or canonical application path, never shared.
    id: String,
    name: String,
    rank: rank::Name,
}

impl App {
    fn new(id: String, name: String) -> Option<Self> {
        let name = name.trim();
        if id.is_empty()
            || name.is_empty()
            || name.len() > 256
            || name.chars().any(|c| {
                c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            return None;
        }
        Some(Self {
            id,
            name: name.into(),
            rank: rank::Name::new(name),
        })
    }
}

#[derive(Default)]
struct Session {
    window: u64,
    visible: Vec<(String, usize)>,
    recent: VecDeque<String>,
    pins: VecDeque<String>,
}

#[derive(Default)]
struct Launcher {
    allowed: Mods,
    apps: Option<Vec<App>>,
    sessions: VecDeque<Session>,
}

impl Native for Launcher {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.allowed = Mods::from_settings(host.settings(), "launchers");
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let Some(window) = host.origin().window() else {
            return;
        };
        if from != OWNER || !self.allowed.allows(from) {
            return;
        }
        let answer = self.answer(
            window,
            to_json(&message),
            desktop::discover,
            desktop::launch,
        );
        if let Ok(data) = from_json(&answer) {
            host.send(from, data);
        }
    }
}

impl Launcher {
    fn answer(
        &mut self,
        window: u64,
        mut value: Value,
        discover: impl FnOnce() -> Result<Vec<App>, &'static str>,
        launch: impl FnOnce(&App) -> bool,
    ) -> Value {
        let Some(request) = value
            .as_object_mut()
            .and_then(|m| m.remove("request"))
            .and_then(|v| v.as_u64())
            .filter(|n| *n <= u64::from(u32::MAX))
        else {
            return json!({"problem":"Invalid launcher request."});
        };
        let mut reply = serde_json::from_value(value)
            .map_err(|_| "Invalid launcher request.")
            .and_then(|action| self.handle(window, action, discover, launch))
            .unwrap_or_else(|problem| json!({"problem":problem}));
        reply["request"] = request.into();
        reply
    }

    fn handle(
        &mut self,
        window: u64,
        action: Request,
        discover: impl FnOnce() -> Result<Vec<App>, &'static str>,
        launch: impl FnOnce(&App) -> bool,
    ) -> Result<Value, &'static str> {
        if let Request::Search {
            text,
            offset,
            refresh,
        } = action
        {
            if text.len() > 256 || !offset.is_multiple_of(PAGE) {
                return Err("Use a shorter search or go back to the first page.");
            }
            if self.apps.is_none() || refresh {
                let mut apps = discover()?;
                apps.sort_unstable_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
                for session in &mut self.sessions {
                    session.visible.clear();
                }
                self.apps = Some(apps);
            }
            let mut session = self
                .sessions
                .iter()
                .position(|s| s.window == window)
                .and_then(|at| self.sessions.remove(at))
                .unwrap_or_else(|| Session {
                    window,
                    ..Session::default()
                });
            let result = session.page(self.apps.as_deref().unwrap_or_default(), &text, offset);
            self.sessions.push_front(session);
            self.sessions.truncate(16);
            return Ok(result);
        }
        let session = self
            .sessions
            .iter_mut()
            .find(|s| s.window == window)
            .ok_or(STALE)?;
        match action {
            Request::Search { .. } => unreachable!(),
            Request::Clear {} => {
                session.recent.clear();
                session.visible.clear();
                Ok(json!({"cleared":true}))
            },
            Request::Pin { ref token } | Request::Launch { ref token } => {
                let (_, at) = std::mem::take(&mut session.visible)
                    .into_iter()
                    .find(|(shown, _)| shown == token)
                    .ok_or(STALE)?;
                let app = self
                    .apps
                    .as_ref()
                    .and_then(|apps| apps.get(at))
                    .ok_or(STALE)?;
                if matches!(action, Request::Pin { .. }) {
                    if let Some(i) = session.pins.iter().position(|id| id == &app.id) {
                        session.pins.remove(i);
                    } else {
                        if session.pins.len() == 4 {
                            return Err("Unpin a shortcut to make room.");
                        }
                        session.pins.push_back(app.id.clone());
                    }
                    return Ok(json!({"changed":true}));
                }
                if !launch(app) {
                    return Err(
                        "The desktop could not open the app. Refresh the list and try again.",
                    );
                }
                session.recent.retain(|id| id != &app.id);
                session.recent.push_front(app.id.clone());
                session.recent.truncate(PAGE);
                Ok(json!({"opened":app.name}))
            },
        }
    }
}

impl Session {
    fn page(&mut self, apps: &[App], text: &str, offset: usize) -> Value {
        let query = text.trim().to_lowercase();
        let mut matches = Vec::new();
        for (i, app) in apps.iter().enumerate() {
            let Some(score) = app.rank.score(&query) else {
                continue;
            };
            let pin = self
                .pins
                .iter()
                .position(|id| id == &app.id)
                .unwrap_or(usize::MAX);
            let recent = self
                .recent
                .iter()
                .position(|id| id == &app.id)
                .unwrap_or(usize::MAX);
            matches.push((std::cmp::Reverse(score), pin, recent, i));
        }
        let total = matches.len();
        let offset = if offset < total {
            offset
        } else {
            0
        };
        let end = (offset + PAGE).min(total);
        if end < total {
            matches.select_nth_unstable(end);
        }
        let page = &mut matches[..end];
        if offset > 0 {
            page.select_nth_unstable(offset);
        }
        page[offset..].sort_unstable();
        let keys = RandomState::new();
        self.visible.clear();
        let mut rows = Vec::with_capacity(end - offset);
        for &(_, pin, recent, i) in &page[offset..] {
            let token = format!("{:016x}", keys.hash_one(i));
            self.visible.push((token.clone(), i));
            rows.push(json!({
                "name": apps[i].name,
                "token": token,
                "pinned": pin != usize::MAX,
                "recent": recent != usize::MAX,
            }));
        }
        json!({"rows":rows, "total":total, "offset":offset, "has_recent":!self.recent.is_empty()})
    }
}
