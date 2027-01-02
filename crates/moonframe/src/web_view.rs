//! `ui.web_view { folder = "../page" }`: a page a package brings, in a web
//! view of its own, that talks with the mod showing it. macOS only so far.
//!
//! It is what a plugin reaches for when Luau can't draw something and it
//! brings a web app that can (`examples/plugins/excalidraw`):
//!
//! - The page is a folder of the package that draws it, and nothing outside
//!   it ([`store`]), under a folder app's policy: an opaque origin, and no
//!   network ([`page`]). So it needs no permission: it knows what its mod
//!   tells it, and can tell nobody else.
//! - The mod's `data` goes to the page, and what the page sends comes to the
//!   mod's `update` as `{ page = id, data = ... }` (`web_view/host.js`).
//! - What the page keeps, the host saves by the mod and `id`. It is not the
//!   mod's state, which holds far less.
//!
//! This is no `ui.browser`, whose pages no mod can talk to.

// keep-sorted start
mod leaving;
#[cfg(feature = "mcp-servers")]
mod mcp_app;
mod page;
mod store;
// keep-sorted end

pub(crate) use page::SCHEME;

use {
    crate::{
        browser::{native::Native, page_frame},
        hosted::{Home, HostView, Messenger, Registry, ViewInit},
    },
    futures::{StreamExt as _, future::LocalBoxFuture},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::Data,
    std::{
        cell::{Cell, RefCell},
        path::PathBuf,
        rc::Rc,
        sync::{Arc, OnceLock},
        time::{Duration, Instant},
    },
    store::{Store, Told},
};

/// The host's half of the conversation, served as `moonframe.js`.
const HOST: &str = include_str!("web_view/host.js");

/// The most pages open at once: each is a process of 100 MB or more. Past it,
/// the one out of sight longest closes; what it keeps stays, and it opens
/// again when it is next shown.
const MAX_PAGES: usize = 4;
/// Out of sight this long, a page has sent all it had and may go.
const UNSEEN: Duration = Duration::from_secs(3);
/// From a draw to when what it hid is known to be hidden.
const HIDING: Duration = Duration::from_millis(100);

/// Where pages keep their values, one file each; unset, those last while the
/// page is open.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Keeps what pages keep in `folder` across launches.
pub(crate) fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// Saves what is left of every page, as the app exits: only what
/// [`settled`] had no turn to wait for, when the system quits the app.
pub(crate) fn flush() -> impl Future<Output = ()> + 'static {
    leaving::end();
    store::flush()
}

/// Done once every page has kept what it still gathered and it is saved:
/// quitting waits for it. `None` when no page is open.
pub(crate) fn settled(cx: &App) -> Option<LocalBoxFuture<'static, ()>> {
    let open: Vec<_> = PAGED.with_borrow(|paged| {
        (paged.iter())
            .filter_map(|paged| paged.view.upgrade()?.read(cx).open())
            .collect()
    });
    leaving::all_settled(&open, cx)
}

/// Registers the view as `web_view`.
pub(crate) fn register(registry: &mut Registry) {
    #[cfg(feature = "mcp-servers")]
    mcp_app::register(registry);
    registry.insert("web_view", PageView::new);
}

/// A view with a page, and when it was last on screen.
struct Paged {
    view: WeakEntity<PageView>,
    drawn: Rc<Cell<Instant>>,
}

thread_local! {
    static PAGED: RefCell<Vec<Paged>> = const { RefCell::new(Vec::new()) };
}

struct PageView {
    id: String,
    store: Result<Arc<Store>, String>,
    page: Option<Rc<Native>>,
    /// The window the page was built in.
    window: Option<WindowId>,
    building: bool,
    /// The page listens.
    ready: bool,
    /// Every page there may be is on screen, in other drawings.
    crowded: bool,
    /// Asks for a place again, while `crowded`.
    retry: Option<Task<()>>,
    /// Takes the page over from the window it is in, while drawn in another.
    following: Option<Task<()>>,
    /// Why the page can't be shown.
    problem: Option<String>,
    /// Why what it keeps is not being saved.
    unsaved: Option<String>,
    folder: Option<Data>,
    data: Option<Data>,
    /// The last `reload` acted on.
    reload: Option<Data>,
    dark: Option<bool>,
    drawn: Rc<Cell<Instant>>,
    home: Option<Home>,
    messenger: Messenger,
    _told: Task<()>,
    _closing: Subscription,
}

impl PageView {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let (sender, mut told) = futures::channel::mpsc::unbounded();
        let task = cx.spawn(async move |this, cx| {
            while let Some(told) = told.next().await {
                if this.update(cx, |view, cx| view.hear(told, cx)).is_err() {
                    break;
                }
            }
        });
        // GPUI takes a page out of its window, which AppKit frees soon after
        // it closed: it has to be out by then.
        let this = cx.weak_entity();
        let closing = cx.on_window_closed(move |cx, closed| {
            let _ = this.update(cx, |view, cx| {
                if view.page.is_some() && view.window == Some(closed) {
                    view.replace(cx);
                }
            });
        });
        // Its window or its tab closed, or the mod shows it no more.
        cx.on_release(|view, cx| {
            if let Some(open) = view.open() {
                view.page = None;
                leaving::leave(open, cx);
            }
        })
        .detach();
        let prop = |key| init.props().get(key).cloned();
        let (id, messenger) = (init.id().to_owned(), init.messenger());
        let home = init.home().cloned();
        let store = match (prop("folder"), home.clone()) {
            (Some(Data::String(folder)), Some(home)) => {
                let file = FOLDER
                    .get()
                    .map(|kept| store::file(kept, init.owner(), &id));
                Store::open(file, home, folder, sender)
            },
            _ => Err("`folder` names the page's folder, beside this file".to_owned()),
        };
        Self {
            id,
            store,
            page: None,
            window: None,
            building: false,
            ready: false,
            crowded: false,
            retry: None,
            following: None,
            problem: None,
            unsaved: None,
            folder: prop("folder"),
            data: prop("data"),
            reload: prop("reload"),
            dark: None,
            drawn: Rc::new(Cell::new(Instant::now())),
            home,
            messenger,
            _told: task,
            _closing: closing,
        }
    }

    /// The page and its store, when it can be told to keep what it has.
    fn open(&self) -> Option<leaving::Open> {
        let page = self.page.as_ref().filter(|_| self.ready)?;
        Some((page.clone(), self.store.as_ref().ok()?.clone()))
    }

    /// Lets go of the page once it has kept what it had; the next draw after
    /// that builds another.
    fn replace(&mut self, cx: &mut Context<Self>) {
        let open = self.open();
        if let Some(page) = &self.page {
            page.detach();
        }
        self.close(cx);
        let Some(open) = open else {
            return;
        };
        self.building = true;
        let parted = leaving::part(open, cx);
        cx.spawn(async move |this, cx| {
            parted.await;
            let _ = this.update(cx, |view, cx| {
                view.building = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets go of the page; the next draw builds another.
    fn close(&mut self, cx: &Context<Self>) {
        let this = cx.weak_entity();
        PAGED.with_borrow_mut(|paged| paged.retain(|paged| paged.view != this));
        self.page = None;
        self.ready = false;
    }

    fn hear(&mut self, told: Told, cx: &mut Context<Self>) {
        match told {
            Told::Verified => {
                if let Some(page) = &self.page {
                    page.load(&page::start());
                }
            },
            Told::Ready => {
                self.ready = true;
                self.give();
            },
            Told::Sent(data) => self.messenger.send(Data::map([
                ("page", Data::from(self.id.as_str())),
                ("data", data),
            ])),
            Told::Failed(why) => {
                self.close(cx);
                self.problem = Some(why);
                cx.notify();
            },
            Told::Saved(result) => {
                let unsaved = result
                    .err()
                    .map(|error| format!("What you do here is not being saved: {error}"));
                if self.unsaved != unsaved {
                    self.unsaved = unsaved;
                    cx.notify();
                }
            },
        }
    }

    /// Hands the page the mod's `data`.
    fn give(&self) {
        if let Some(page) = self.page.as_ref().filter(|_| self.ready) {
            let data = moonframe_providers::to_json(self.data.as_ref().unwrap_or(&Data::Nil));
            page.call_on("moonframe", "__give", &data);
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
        self.retry = None;
        match page::build(store, window, cx) {
            Ok(page) => {
                self.page = Some(Rc::new(page));
                self.window = Some(window.window_handle().window_id());
                self.dark = None;
                PAGED.with_borrow_mut(|paged| {
                    paged.push(Paged {
                        view: cx.weak_entity(),
                        drawn: self.drawn.clone(),
                    });
                });
            },
            Err(error) => self.problem = Some(error),
        }
        cx.notify();
    }
}

/// The page to take for one more to open: none while there is room, an error
/// when every page is on screen.
fn spare(cx: &App) -> Result<Option<WeakEntity<PageView>>, ()> {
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

/// How long until a page drawn lately may count as out of sight. None when
/// all were drawn long ago: those on screen stay until something is drawn.
fn until_unseen() -> Option<Duration> {
    PAGED.with_borrow(|paged| {
        (paged.iter())
            .filter_map(|paged| UNSEEN.checked_sub(paged.drawn.get().elapsed()))
            .min()
    })
}

/// Builds the page again where `view` is drawn now, if it moved there: the
/// window it was in, `from`, shows it no more once that has drawn. It asks
/// less and less often, then stops until the next draw, so an idle window has
/// no timer.
fn follow(from: Option<WindowId>, cx: &Context<PageView>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        for times in [1, 2, 4, 8, 16] {
            cx.background_executor().timer(HIDING * times).await;
            let waiting = this.update(cx, |view, cx| {
                let Some(page) = view.page.as_ref().filter(|_| view.window == from) else {
                    return false;
                };
                let hidden = page.hidden();
                if hidden {
                    view.replace(cx);
                }
                !hidden
            });
            if !matches!(waiting, Ok(true)) {
                break;
            }
        }
        let _ = this.update(cx, |view, _| view.following = None);
    })
}

/// Wakes `view` once there is a place for its page. It stops when only a draw
/// can free one, which starts it again, so an idle window has no timer.
fn wait_for_place(cx: &Context<PageView>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let mut wait = HIDING;
        loop {
            cx.background_executor().timer(wait).await;
            let next = this.update(cx, |_, cx| {
                if spare(cx).is_ok() {
                    cx.notify();
                    return None;
                }
                until_unseen()
            });
            let Ok(Some(next)) = next else {
                break;
            };
            wait = next + HIDING;
        }
    })
}

/// Whether one more page may open, after taking one that is out of sight.
fn make_room(cx: &mut Context<PageView>) -> bool {
    let Ok(oldest) = spare(cx) else {
        return false;
    };
    if let Some(oldest) = oldest {
        let _ = oldest.update(cx, |view, cx| view.close(cx));
    }
    true
}

impl HostView for PageView {
    fn set_props(&mut self, props: &Data, cx: &mut Context<Self>) {
        // Other props (`outline`) change too: only new data is written out.
        let data = props.get("data");
        if data != self.data.as_ref() {
            self.data = data.cloned();
            self.give();
        }
        let (folder, reload) = (props.get("folder"), props.get("reload"));
        if folder != self.folder.as_ref() || reload != self.reload.as_ref() {
            if let (Some(Data::String(folder)), Some(home), Ok(store)) =
                (folder, self.home.clone(), &self.store)
            {
                let folder = folder.clone();
                store.run(move |kept| kept.serve(&home, &folder));
            }
            self.folder = folder.cloned();
            self.reload = reload.cloned();
            self.problem = None;
            self.replace(cx);
        }
        cx.notify();
    }
}

impl Render for PageView {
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
        if self.crowded && !self.building {
            self.retry = Some(wait_for_place(cx));
        }
        let elsewhere =
            self.page.is_some() && self.window != Some(window.window_handle().window_id());
        // One at a time: a window that animates draws again before it is done.
        if elsewhere && self.following.is_none() {
            self.following = Some(follow(self.window, cx));
        }
        let problem = match &self.store {
            Err(why) => Some(format!("This page can't be shown: {why}")),
            Ok(_) if elsewhere => Some("It is open in another window.".to_owned()),
            Ok(_) if self.crowded => Some("Close another page like this to see it.".to_owned()),
            Ok(_) => (self.problem.as_ref())
                .map(|why| format!("This page can't be shown: {why}"))
                .or_else(|| self.unsaved.clone()),
        };
        let dark = cx.theme().is_dark();
        if let Some(page) = &self.page
            && self.dark != Some(dark)
        {
            page.set_dark(dark);
            self.dark = Some(dark);
        }
        let page =
            (self.page.as_ref().filter(|_| !elsewhere)).and_then(|page| page_frame(page, cx));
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
