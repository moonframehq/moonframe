//! The `excalidraw` view (`ui.view { name = "excalidraw" }`, which the
//! `excalidraw` component draws): the Excalidraw editor, from the bundle in
//! `third_party/excalidraw`, in a web view of its own. macOS only so far.
//!
//! The drawing is kept here, not by the mod ([`store`]): a scene is soon past
//! what Luau may hold. The page sends the elements that changed, and a thread
//! of the drawing's own keeps and saves them. The mod lists the elements it
//! wants (`elements`, and `remove` for the user's) and the page writes only
//! what changed in that list since the last one, so neither overwrites the
//! other (`third_party/excalidraw/src/merge.js`). It hears back
//! `{ outline }`: the drawing in words, which an agent's `look` reads.
//!
//! This is no `ui.browser`: that has no way to talk to a page, and keeps
//! none. The page here is the host's own code, under a folder app's policy
//! (an opaque origin, no network), served from the bundle alone.

// keep-sorted start
mod assets;
mod page;
mod store;
// keep-sorted end

pub(crate) use {assets::SCHEME, store::flush};

use {
    crate::{
        alerts::Alerts,
        browser::{allowed_external_url, native::Native, page_frame},
        hosted::{HostView, Messenger, Registry, ViewInit},
    },
    futures::StreamExt as _,
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::Data,
    serde_json::{Value, json},
    std::{
        cell::{Cell, RefCell},
        path::PathBuf,
        rc::Rc,
        sync::{Arc, OnceLock},
        time::{Duration, Instant},
    },
    store::{Store, Told},
};

/// The most drawings with a page at once: each is a process of 100 MB or
/// more. Past it, the one out of sight longest gives its page up; the
/// drawing itself is kept, and is there again when it is next shown.
const MAX_PAGES: usize = 4;
/// Out of sight this long, a page has sent all it had and may go.
const UNSEEN: Duration = Duration::from_secs(3);

/// The lists the page takes.
const LISTS: [&str; 2] = ["elements", "remove"];

/// Where drawings are kept, one file each; unset, they last while open.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Keeps drawings in `folder` across launches.
pub(crate) fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// Registers the view as `excalidraw`.
pub(crate) fn register(registry: &mut Registry) {
    registry.insert("excalidraw", Excalidraw::new);
}

/// A view with a page, and when it was last on screen.
struct Paged {
    view: WeakEntity<Excalidraw>,
    drawn: Rc<Cell<Instant>>,
}

thread_local! {
    static PAGED: RefCell<Vec<Paged>> = const { RefCell::new(Vec::new()) };
}

struct Excalidraw {
    store: Result<Arc<Store>, String>,
    page: Option<Rc<Native>>,
    building: bool,
    /// The page has its drawing and takes what the mod lists.
    ready: bool,
    /// Every page there may be is on screen, in other drawings.
    crowded: bool,
    /// Why the page can't open.
    problem: Option<String>,
    /// Why the drawing is not being saved.
    unsaved: Option<String>,
    /// What the mod lists, as it gave it and as the page takes it.
    given: [Option<Data>; 2],
    listed: Value,
    /// The last `show` acted on.
    shown: Option<Data>,
    dark: Option<bool>,
    drawn: Rc<Cell<Instant>>,
    alerts: Alerts,
    messenger: Messenger,
    _told: Task<()>,
}

impl Excalidraw {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let (sender, mut told) = futures::channel::mpsc::unbounded();
        let file = FOLDER
            .get()
            .map(|folder| store::file(folder, init.owner(), init.id()));
        let task = cx.spawn(async move |this, cx| {
            while let Some(told) = told.next().await {
                if this.update(cx, |view, cx| view.hear(told, cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            store: Store::open(file, init.id(), sender),
            page: None,
            building: false,
            ready: false,
            crowded: false,
            problem: None,
            unsaved: None,
            given: LISTS.map(|key| init.props().get(key).cloned()),
            listed: listed(init.props()),
            shown: init.props().get("show").cloned(),
            dark: None,
            drawn: Rc::new(Cell::new(Instant::now())),
            alerts: Alerts::default(),
            messenger: init.messenger(),
            _told: task,
        }
    }

    fn hear(&mut self, told: Told, cx: &mut Context<Self>) {
        match told {
            Told::Ready => {
                self.ready = true;
                self.give();
                cx.notify();
            },
            Told::Outline(outline) => self
                .messenger
                .send(Data::map([("outline", Data::String(outline))])),
            Told::Link(url) => {
                if let Some(url) = allowed_external_url(&url)
                    && self.alerts.may_open()
                {
                    cx.open_url(&url);
                }
            },
            Told::Saved(result) => {
                let unsaved = result
                    .err()
                    .map(|error| format!("This drawing is not being saved: {error}"));
                if self.unsaved != unsaved {
                    self.unsaved = unsaved;
                    cx.notify();
                }
            },
        }
    }

    /// Hands the page what the mod lists.
    fn give(&self) {
        if let Some(page) = self.page.as_ref().filter(|_| self.ready) {
            page.call_on("__moonframeExcalidraw", "give", &self.listed);
        }
    }

    /// Builds the page, if there is room for another.
    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.building = false;
        let Ok(store) = &self.store else {
            return;
        };
        if self.page.is_some() {
            return;
        }
        if !make_room(cx) {
            // Drawn again only to say so: `render` asks again.
            if !self.crowded {
                self.crowded = true;
                cx.notify();
            }
            return;
        }
        self.crowded = false;
        match page::build(store, window, cx) {
            Ok(page) => {
                self.page = Some(Rc::new(page));
                self.dark = None;
                PAGED.with_borrow_mut(|paged| {
                    paged.push(Paged {
                        view: cx.weak_entity(),
                        drawn: self.drawn.clone(),
                    });
                });
            },
            Err(error) => self.problem = Some(format!("Excalidraw can't open: {error}")),
        }
        cx.notify();
    }
}

/// The page to take for one more to open: none while there is room, an error
/// when every page is on screen.
fn spare(cx: &App) -> Result<Option<WeakEntity<Excalidraw>>, ()> {
    PAGED.with_borrow_mut(|paged| {
        paged.retain(|paged| paged.view.upgrade().is_some());
        if paged.len() < MAX_PAGES {
            return Ok(None);
        }
        paged
            .iter()
            .filter(|paged| {
                // One in another window may be on screen and not drawn lately.
                paged.drawn.get().elapsed() > UNSEEN
                    && paged.view.upgrade().is_some_and(|view| {
                        let view = view.read(cx);
                        view.page.as_ref().is_none_or(|page| page.hidden())
                    })
            })
            .min_by_key(|paged| paged.drawn.get())
            .map(|paged| Some(paged.view.clone()))
            .ok_or(())
    })
}

/// Whether one more page may open, after taking one that is out of sight.
fn make_room(cx: &mut Context<Excalidraw>) -> bool {
    let Ok(oldest) = spare(cx) else {
        return false;
    };
    if let Some(oldest) = oldest {
        PAGED.with_borrow_mut(|paged| paged.retain(|paged| paged.view != oldest));
        let _ = oldest.update(cx, |view, _| {
            view.page = None;
            view.ready = false;
        });
    }
    true
}

/// `elements` and `remove` as the page takes them: lists, whatever was given.
fn listed(props: &Data) -> Value {
    LISTS
        .iter()
        .map(|key| {
            let list = match props.get(key) {
                Some(list @ Data::List(_)) => moonframe_providers::to_json(list),
                _ => json!([]),
            };
            ((*key).to_owned(), list)
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

impl HostView for Excalidraw {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        // Each new outline comes back here too: only a new list is written
        // out for the page.
        if LISTS
            .iter()
            .zip(&self.given)
            .any(|(key, given)| props.get(key) != given.as_ref())
        {
            self.given = LISTS.map(|key| props.get(key).cloned());
            self.listed = listed(props);
            self.give();
        }
        let show = props.get("show").cloned();
        if show != self.shown {
            self.shown = show;
            if let Some(page) = self.page.as_ref().filter(|_| self.ready) {
                page.call_on("__moonframeExcalidraw", "show", &Value::Null);
            }
        }
        cx.notify();
    }
}

impl Render for Excalidraw {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn.set(Instant::now());
        if self.page.is_none()
            && !self.building
            && self.store.is_ok()
            && self.problem.is_none()
            && (!self.crowded || spare(cx).is_ok())
        {
            // Outside this frame, as it makes a view of the window's.
            self.building = true;
            cx.spawn_in(window, async move |this, cx| {
                let _ = this.update_in(cx, |view, window, cx| view.build(window, cx));
            })
            .detach();
        }
        let problem = match &self.store {
            Err(error) => Some(error.clone()),
            Ok(_) if self.crowded => Some("Close another drawing to see this one.".to_owned()),
            Ok(_) => self.problem.clone().or_else(|| self.unsaved.clone()),
        };
        let dark = cx.theme().is_dark();
        if let Some(page) = &self.page
            && self.dark != Some(dark)
        {
            page.set_dark(dark);
            self.dark = Some(dark);
        }
        let page = self.page.as_ref().and_then(|page| page_frame(page, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(problem.map(|problem| {
                div()
                    .p_3()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(problem)
            }))
            .children(page.map(|page| div().flex_1().min_h_0().child(page)))
    }
}
