//! What makes a `ui.document`'s page sealed, and what it tells its mod.
//!
//! The page is built with its scripts off and a session of its own that
//! keeps nothing (see `native`), on macOS with WebKit's content rules
//! blocking every load but `about:` and `data:`. The document it is given
//! starts with a Content-Security-Policy that refuses scripts and every
//! load besides inline styles and `data:` pictures and fonts, so it holds
//! where the rules do not reach (Windows), and with `color-scheme`, so its
//! defaults follow the app's light or dark look. The host's own script
//! ([`SCRIPT`]), the only one that runs, reports links, scrolling, the
//! selection and edits, finds text, and hands the app back the keys its
//! element lists ([`Reported::Key`]); nothing is followed: every navigation
//! but the load itself is refused.

#![cfg_attr(
    not(all(feature = "browser", any(target_os = "macos", windows))),
    allow(dead_code, reason = "only the native web views build and report")
)]

use {
    super::with,
    moonframe_core::{Chord, Data, Document, DocumentScroll, DocumentScrollTo, Held, MAX_HTML},
    serde::Deserialize,
};

/// The host's script, run in every load before the document's own content:
/// find (`sealed/find.js`) and the rest, in one block keeping their names
/// to themselves.
pub(crate) const SCRIPT: &str = concat!(
    "{\n",
    include_str!("sealed/find.js"),
    include_str!("sealed.js"),
    "}\n"
);

/// The address a sealed page shows, the only one it may load.
pub(crate) const BLANK: &str = "about:blank";

/// The longest report read: a whole document's HTML as JSON writes it.
/// One past the most `html` takes is read, to tell the mod it is too large.
pub(crate) const MAX_REPORT: usize = 3 * MAX_HTML;

/// What comes first in every sealed document, marked for the editor to
/// leave out of the HTML it reports.
const SEAL: &str = concat!(
    "<!doctype html>",
    "<meta data-moonframe http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; ",
    "style-src 'unsafe-inline' data:; img-src data:; font-src data:; media-src data:; ",
    "form-action 'none'; base-uri 'none'\">",
    "<meta data-moonframe http-equiv=\"x-dns-prefetch-control\" content=\"off\">",
    "<meta data-moonframe name=\"color-scheme\" content=\"light dark\">",
);

/// `html` as the page loads it: [`SEAL`] first, so nothing in it runs or
/// loads before the policy holds.
pub(crate) fn sealed(html: &str) -> String {
    let mut out = String::with_capacity(SEAL.len() + html.len());
    out.push_str(SEAL);
    out.push_str(html);
    out
}

/// What the host's script reports.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum Reported {
    Link {
        url: String,
        #[serde(default)]
        text: String,
        /// The keys held as it was clicked, as the page's event says.
        #[serde(default)]
        shift: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
        /// ⌘ on macOS, Super or the Windows key elsewhere.
        #[serde(default)]
        meta: bool,
        /// The event's `detail`: 0 for a key press, else the clicks in a row.
        #[serde(default)]
        detail: u32,
    },
    Scroll {
        y: f64,
        height: f64,
        content: f64,
    },
    Select {
        text: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    /// An edit; `large` when the document grew past what `html` takes,
    /// and is not sent.
    Change {
        #[serde(default)]
        html: String,
        #[serde(default)]
        large: bool,
    },
    /// How many matches of the element's `find` the document holds now.
    Found {
        count: usize,
    },
    /// The document lost the keyboard; `edited` when typed into since the
    /// last `done`, or since it loaded.
    Done {
        #[serde(default)]
        html: String,
        #[serde(default)]
        large: bool,
        #[serde(default)]
        edited: bool,
    },
    /// A key of the element's `app_keys` pressed in the document, as the
    /// chord names it, for the app to take.
    Key {
        key: String,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        shift: bool,
    },
}

/// What `body`, a message from the page, reports; `None` for anything else.
pub(crate) fn read(body: &str) -> Option<Reported> {
    if body.len() > MAX_REPORT {
        return None;
    }
    serde_json::from_str(body).ok()
}

/// A document page's state: what its mod gave, what the view shows, and
/// what is still to do once the view can take it.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The HTML the mod gave last (the file's, for `src`).
    html: String,
    /// The mod gave other HTML since the view last took it.
    given: bool,
    /// The HTML the view shows: what it was given, not sealed yet, or what
    /// its editor reported since; `None` before its first load. New HTML
    /// from the mod loads unless it is this, so an edit given back loads
    /// nothing, the HTML from before the edit loads again, and HTML the mod
    /// leaves as it was never undoes edits it was not given.
    shown: Option<String>,
    /// What a view built in place of a lost one shows, unless the mod gave
    /// other HTML since: what that one showed, its edits with it.
    again: Option<String>,
    /// The view finished its last load.
    ready: bool,
    /// The editing switch the loaded document was last given.
    switched: Option<bool>,
    /// The view may load: built, and on macOS with its rules in place.
    sealed: bool,
    editable: bool,
    /// The keys the document hands back to the app.
    app_keys: Vec<Chord>,
    /// The keys the loaded document was last given: none as it loads.
    handed: Vec<Chord>,
    dark: Option<bool>,
    asked: Option<DocumentScrollTo>,
    /// Where to scroll once the document is loaded.
    pending: Option<DocumentScroll>,
    link: Option<Data>,
    /// A link's click says which keys were held (`held = true`).
    held: bool,
    scroll: Option<Data>,
    select: Option<Data>,
    change: Option<Data>,
    done: Option<Data>,
    /// The element's `find` and `find_index` (none: `""` and 0), and what
    /// the loaded document was last given; `found` to tell its count.
    find: (String, usize),
    finding: (String, usize),
    found: Option<Data>,
}

#[cfg(test)]
impl Reported {
    /// A plain click on a link, no key held.
    pub(crate) fn link(url: &str, text: &str) -> Self {
        Self::Link {
            url: url.to_owned(),
            text: text.to_owned(),
            shift: false,
            alt: false,
            ctrl: false,
            meta: false,
            detail: 1,
        }
    }
}

/// What the view is to do now.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Work {
    /// Load this sealed HTML.
    pub load: Option<String>,
    /// Look light or dark.
    pub dark: Option<bool>,
    /// Calls to the host's script: a function of `__moonframeDocument` and
    /// its argument.
    pub calls: Vec<(&'static str, serde_json::Value)>,
}

impl State {
    /// Takes what `element` asks this frame, with its HTML and the app's
    /// look.
    pub(crate) fn update(&mut self, element: &Document, html: &str, dark: bool) {
        self.link.clone_from(&element.link);
        self.held = element.held;
        self.scroll.clone_from(&element.scroll);
        self.select.clone_from(&element.select);
        self.change.clone_from(&element.change);
        self.done.clone_from(&element.done);
        self.found.clone_from(&element.found);
        self.find = (
            element.find.clone().unwrap_or_default(),
            element.find_index.unwrap_or(0),
        );
        if self.html != html {
            html.clone_into(&mut self.html);
            self.given = true;
        }
        self.editable = element.editable;
        self.app_keys.clone_from(&element.app_keys);
        self.dark = Some(dark);
        if self.asked != element.scroll_to {
            self.asked.clone_from(&element.scroll_to);
            self.pending = element.scroll_to.as_ref().map(|asked| asked.to.clone());
        }
    }

    /// The view is built and may load.
    pub(crate) fn seal(&mut self) {
        self.sealed = true;
    }

    /// The view is lost, and another is to be built in its place.
    pub(crate) fn lost(&mut self) {
        self.sealed = false;
        self.ready = false;
        self.again = self.shown.take().or(self.again.take());
    }

    /// The view finished a load.
    pub(crate) fn loaded(&mut self) {
        if self.shown.is_some() {
            self.ready = true;
        }
    }

    /// What the view is to do, given the look it was last given: the mod's
    /// document to load, unless it is the one shown; then, once it has
    /// loaded, the editing switch and where to scroll.
    pub(crate) fn work(&mut self, look: Option<bool>) -> Work {
        let mut work = Work::default();
        if !self.sealed {
            return work;
        }
        if look != self.dark {
            work.dark = self.dark;
        }
        let given = std::mem::take(&mut self.given);
        let again = self.again.take().filter(|_| !given);
        if (given || self.shown.is_none()) && self.shown.as_deref() != Some(self.html.as_str()) {
            let html = again.unwrap_or_else(|| self.html.clone());
            work.load = Some(sealed(&html));
            self.shown = Some(html);
            self.ready = false;
            self.switched = None;
            // A new page's script has found nothing yet.
            self.finding = (String::new(), 0);
            self.handed.clear();
        }
        if self.ready {
            if self.switched != Some(self.editable) {
                self.switched = Some(self.editable);
                work.calls
                    .push(("setEditable", serde_json::Value::Bool(self.editable)));
            }
            if self.finding != self.find {
                self.finding.clone_from(&self.find);
                let (query, index) = &self.find;
                work.calls.push((
                    "setFind",
                    serde_json::json!({ "query": query, "index": index }),
                ));
            }
            if self.handed != self.app_keys {
                self.handed.clone_from(&self.app_keys);
                work.calls.push(("setAppKeys", app_keys(&self.app_keys)));
            }
            match self.pending.take() {
                Some(DocumentScroll::Y(y)) => work.calls.push(("scrollToY", serde_json::json!(y))),
                Some(DocumentScroll::Id(id)) => {
                    work.calls
                        .push(("scrollToId", serde_json::Value::String(id)));
                },
                None => {},
            }
        }
        work
    }

    /// The message `reported` makes for the mod, if it asked for one.
    pub(crate) fn report(&mut self, reported: Reported) -> Option<Data> {
        let number = |value: f64| Data::Number(value.round());
        match reported {
            Reported::Link {
                url,
                text,
                shift,
                alt,
                ctrl,
                meta,
                detail,
            } => {
                let msg = with(self.link.as_ref()?, [
                    ("url", Data::String(url)),
                    ("text", Data::String(text)),
                ]);
                if !self.held {
                    return Some(msg);
                }
                let held = Held {
                    shift,
                    alt,
                    ctrl,
                    cmd: meta,
                    secondary: if cfg!(target_os = "macos") {
                        meta
                    } else {
                        ctrl
                    },
                };
                Some(with(&held.added_to(&msg), [(
                    "clicks",
                    Data::Integer(i64::from(detail)),
                )]))
            },
            Reported::Scroll { y, height, content } => Some(with(self.scroll.as_ref()?, [
                ("y", number(y)),
                ("height", number(height)),
                ("content_height", number(content)),
            ])),
            Reported::Select {
                text,
                x,
                y,
                width,
                height,
            } => Some(with(self.select.as_ref()?, [
                ("text", Data::String(text)),
                ("x", number(x)),
                ("y", number(y)),
                ("width", number(width)),
                ("height", number(height)),
            ])),
            Reported::Change { html, large } if self.editable => {
                self.edited(html, large, self.change.clone())
            },
            Reported::Done {
                html,
                large,
                edited,
            } if self.editable => {
                let done = self
                    .done
                    .as_ref()
                    .map(|done| with(done, [("edited", Data::Bool(edited))]));
                self.edited(html, large, done)
            },
            Reported::Found { count } => Some(with(self.found.as_ref()?, [(
                "count",
                Data::Number(count as f64),
            )])),
            // A key is the app's, never a message: see [`State::app_key`].
            Reported::Change { .. } | Reported::Done { .. } | Reported::Key { .. } => None,
        }
    }

    /// The chord of `app_keys` a [`Reported::Key`] names, if the element
    /// lists it: the page's word alone hands the app no key, never one held
    /// with ctrl or cmd, and none while the document is edited.
    pub(crate) fn app_key(&self, key: &str, alt: bool, shift: bool) -> Option<&Chord> {
        if self.editable {
            return None;
        }
        self.app_keys.iter().find(|chord| {
            chord.key == key
                && chord.alt == alt
                && chord.shift == shift
                && !(chord.ctrl || chord.cmd || chord.secondary)
        })
    }
}

/// `keys` as the host's script takes them: the key, as the chord names it,
/// and whether alt and shift are held.
fn app_keys(keys: &[Chord]) -> serde_json::Value {
    keys.iter()
        .map(
            |chord| serde_json::json!({ "key": chord.key, "alt": chord.alt, "shift": chord.shift }),
        )
        .collect()
}

impl State {
    /// `msg` with the edited `html`, which the view now shows; or, when it
    /// grew past what `html` takes back, with `error` saying so instead.
    fn edited(&mut self, html: String, large: bool, msg: Option<Data>) -> Option<Data> {
        let large = large || html.len() > MAX_HTML;
        if !large {
            self.shown = Some(html.clone());
        }
        if large {
            return Some(with(msg.as_ref()?, [(
                "error",
                Data::String(format!(
                    "the document is larger than the {MAX_HTML} bytes `html` takes"
                )),
            )]));
        }
        Some(with(msg.as_ref()?, [("html", Data::String(html))]))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
