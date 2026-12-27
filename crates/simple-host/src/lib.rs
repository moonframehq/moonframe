//! Simple as a host for clients elsewhere, with no window of its own
//! (`plans/simple-mobile.md`).
//!
//! A [`Session`] is one client, such as a phone: it says which window it shows
//! and how large, gets that window's look and tree, and sends back what was
//! tapped or typed. It knows nothing of how messages travel, and encrypts and
//! admits nobody: whoever holds the connection does that first.
//!
//! Messages are JSON, one each. From the client:
//!
//! - `{ "show": { "mod", "platform", "renderer", "width", "height", "dark",
//!   "rows"? } }`: this window, on this screen. `rows` is `{ module: { list:
//!   [start, len] } }`.
//! - `{ "act": name, "value"? }`: what the control so named in the tree sends.
//! - `{ "hide": true }`: no window.
//!
//! To the client: `{ "styles" }`, `{ "view": tree }`, and `{ "failed": why }`,
//! after which it is sent the view as it now is. Each `act` ends with
//! `{ "answered": true }`, after the view it led to: until all are answered, a
//! view may be from before what the client typed last.

use {
    moonframe_core::{Data, ListWindow, RemoteScreen, Workspace},
    serde::Deserialize,
    serde_json::{Value as Json, json},
    std::collections::BTreeMap,
};

/// The longest message a client may send.
pub const MAX_MESSAGE: usize = 128 * 1024;
/// The largest screen side, in points: a view may build as much as fits.
const MAX_SIDE: u32 = 4096;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("a message of {0} bytes is too long")]
    TooLong(usize),
    #[error("not a message: {0}")]
    Unreadable(#[from] serde_json::Error),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Message {
    Show(Show),
    Hide(bool),
    #[serde(untagged)]
    Act(Act),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Act {
    act: String,
    value: Option<Json>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Show {
    r#mod: String,
    platform: Platform,
    renderer: String,
    width: u32,
    height: u32,
    #[serde(default)]
    dark: bool,
    #[serde(default)]
    rows: BTreeMap<String, BTreeMap<String, (usize, usize)>>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Platform {
    Android,
    Ios,
}

/// One client and the window it shows.
pub struct Session {
    /// Which windows it may ask for, by name.
    may_show: Box<dyn Fn(&str) -> bool>,
    shown: Option<Shown>,
}

struct Shown {
    name: String,
    screen: RemoteScreen,
    /// What the client has, so only what is new is sent.
    tree: Json,
    styles: Json,
    /// It was told the window cannot be shown, which it need not hear again.
    broken: bool,
}

impl Session {
    /// A client that may show what `may_show` says: the user's windows, and
    /// not the app's shell, its settings or its developer tools, which are
    /// modules too.
    pub fn new(may_show: impl Fn(&str) -> bool + 'static) -> Self {
        Self {
            may_show: Box::new(may_show),
            shown: None,
        }
    }

    /// Takes one message, and returns what to answer. An error is a client
    /// that does not speak this: end the connection.
    pub fn receive(
        &mut self,
        workspace: &mut Workspace,
        message: &[u8],
    ) -> Result<Vec<Json>, Error> {
        if message.len() > MAX_MESSAGE {
            return Err(Error::TooLong(message.len()));
        }
        match serde_json::from_slice(message)? {
            Message::Show(show) => {
                let (name, screen) = show.screen();
                if !(self.may_show)(&name) {
                    self.close(workspace);
                    return Ok(vec![failed("this window can't be shown")]);
                }
                match &mut self.shown {
                    Some(shown) if shown.name == name => shown.screen = screen,
                    _ => {
                        self.close(workspace);
                        self.shown = Some(Shown {
                            name,
                            screen,
                            tree: Json::Null,
                            styles: Json::Null,
                            broken: false,
                        });
                    },
                }
            },
            Message::Hide(true) => self.close(workspace),
            Message::Hide(false) => {},
            Message::Act(act) => {
                let mut news = self.act(workspace, &act);
                news.push(json!({ "answered": true }));
                return Ok(news);
            },
        }
        Ok(self.refresh(workspace))
    }

    fn act(&mut self, workspace: &mut Workspace, Act { act, value }: &Act) -> Vec<Json> {
        let Some(shown) = &mut self.shown else {
            return vec![failed("no window is shown")];
        };
        let value = value.as_ref().map(data);
        let mut news = Vec::new();
        if let Err(error) = workspace.remote_act(&shown.name, &shown.screen, act, value) {
            news.push(failed(&error.to_string()));
            // It drew something that is not so: what is, once more.
            shown.tree = Json::Null;
        }
        news.extend(self.refresh(workspace));
        news
    }

    /// What the client does not have yet: call it as the workspace changed,
    /// at most as often as the client should draw.
    pub fn refresh(&mut self, workspace: &mut Workspace) -> Vec<Json> {
        let Some(shown) = &mut self.shown else {
            return Vec::new();
        };
        let mut news = Vec::new();
        let drawn = workspace.remote_view(&shown.name, &shown.screen);
        match drawn {
            Ok(view) => {
                shown.broken = false;
                // After the draw, which says what parts there are.
                if let Ok(styles) = workspace.remote_styles(&shown.name)
                    && styles != shown.styles
                {
                    news.push(json!({ "styles": styles }));
                    shown.styles = styles;
                }
                if view.tree != shown.tree {
                    news.push(json!({ "view": view.tree }));
                    shown.tree = view.tree;
                }
            },
            // Why may name files of this computer.
            Err(_) if shown.broken => {},
            Err(_) => {
                shown.broken = true;
                // It is sent whole once it draws again.
                shown.tree = Json::Null;
                news.push(failed("this window can't be shown"));
            },
        }
        news
    }

    /// The client is gone, or shows no window.
    pub fn close(&mut self, workspace: &mut Workspace) {
        if let Some(shown) = self.shown.take() {
            workspace.close_remote(&shown.name);
        }
    }
}

impl Show {
    fn screen(self) -> (String, RemoteScreen) {
        let window = |(start, len)| ListWindow { start, len };
        let screen = RemoteScreen {
            platform: match self.platform {
                Platform::Android => "android",
                Platform::Ios => "ios",
            }
            .to_owned(),
            renderer: self.renderer,
            size: (self.width.min(MAX_SIDE), self.height.min(MAX_SIDE)),
            dark: self.dark,
            rows: self
                .rows
                .into_iter()
                .map(|(module, lists)| {
                    let lists = lists.into_iter().map(|(id, rows)| (id, window(rows)));
                    (module, lists.collect())
                })
                .collect(),
        };
        (self.r#mod, screen)
    }
}

fn failed(why: &str) -> Json {
    json!({ "failed": why })
}

fn data(json: &Json) -> Data {
    match json {
        Json::Null => Data::Nil,
        Json::Bool(value) => Data::Bool(*value),
        Json::Number(value) => match value.as_i64() {
            Some(value) => Data::Integer(value),
            None => Data::Number(value.as_f64().unwrap_or_default()),
        },
        Json::String(value) => Data::String(value.clone()),
        Json::Array(values) => Data::List(values.iter().map(data).collect()),
        Json::Object(fields) => Data::Map(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), data(value)))
                .collect(),
        ),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
