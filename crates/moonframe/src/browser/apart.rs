//! WebView2 InPrivate pages may share a session. All main windows on the
//! GPUI thread must agree on its identity until the last native page drops.

use {
    super::Browsers,
    moonframe_core::Browser,
    std::{
        cell::{Cell, RefCell},
        path::PathBuf,
        rc::{Rc, Weak},
        sync::Arc,
    },
};

thread_local! {
    // Only pages own the session, including a page still building its view.
    static ACTIVE: RefCell<Weak<Session>> = const { RefCell::new(Weak::new()) };
}

pub(super) struct Window {
    wake: Arc<dyn Fn() + Send + Sync>,
    retry: Cell<bool>,
    contended: Cell<bool>,
}

impl Window {
    pub(super) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Rc<Self> {
        Rc::new(Self {
            wake,
            retry: Cell::new(false),
            contended: Cell::new(false),
        })
    }
}

pub(super) struct Session {
    owner: String,
    name: String,
    storage: Option<PathBuf>,
    holders: RefCell<Vec<Weak<Window>>>,
    waiting: RefCell<Vec<Weak<Window>>>,
}

/// Remember a window once, without keeping it alive.
fn register(list: &RefCell<Vec<Weak<Window>>>, window: &Rc<Window>) -> bool {
    let mut list = list.borrow_mut();
    list.retain(|entry| entry.strong_count() > 0);
    let weak = Rc::downgrade(window);
    if list.iter().any(|entry| entry.ptr_eq(&weak)) {
        return false;
    }
    list.push(weak);
    true
}

impl Drop for Session {
    fn drop(&mut self) {
        for holder in self.holders.get_mut().iter().filter_map(Weak::upgrade) {
            holder.contended.set(false);
        }
        for window in self.waiting.get_mut().iter().filter_map(Weak::upgrade) {
            window.retry.set(true);
            (window.wake)();
        }
    }
}

impl Browsers {
    pub(super) fn keep_apart(
        &mut self,
        owner: &str,
        element: &Browser,
        key: &str,
    ) -> Result<Option<Rc<Session>>, String> {
        let (Some(window), Some(name)) = (self.profiles.clone(), element.profile.as_ref()) else {
            return Ok(None);
        };
        // A replacement can release the last reference here. If a native
        // build is still in flight, its page owns the session until it ends.
        if self
            .pages
            .get(key)
            .is_some_and(|page| page.profile.name().is_some_and(|old| old != name))
        {
            self.close(key);
        }
        while let Some(id) = self.idle(|page| {
            page.profile
                .name()
                .is_some_and(|old| old != name || page.owner != owner)
        }) {
            self.close(&id);
        }
        let current = ACTIVE.with_borrow(Weak::upgrade);
        let session = current.unwrap_or_else(|| {
            let session = Rc::new(Session {
                name: name.clone(),
                owner: owner.to_owned(),
                storage: self.storage.clone(),
                holders: RefCell::default(),
                waiting: RefCell::default(),
            });
            ACTIVE.with_borrow_mut(|active| *active = Rc::downgrade(&session));
            session
        });
        if session.owner == owner && session.name == *name && session.storage == self.storage {
            register(&session.holders, &window);
            if !session.waiting.borrow().is_empty() {
                window.contended.set(true);
            }
            return Ok(Some(session));
        }
        if register(&session.waiting, &window) {
            for holder in session.holders.borrow().iter().filter_map(Weak::upgrade) {
                if !holder.contended.replace(true) && !Rc::ptr_eq(&holder, &window) {
                    (holder.wake)();
                }
            }
        }
        Err("a page with another profile is open: Windows shows one profile at a time".to_owned())
    }

    /// A waiting main window cannot itself evict another window's hidden
    /// pages. Release those here or when the visible ones next go idle.
    pub(super) fn release_idle_profiles(&mut self) {
        let Some(window) = self
            .profiles
            .clone()
            .filter(|window| window.contended.get())
        else {
            return;
        };
        let waiting = ACTIVE.with_borrow(Weak::upgrade).is_some_and(|session| {
            session
                .waiting
                .borrow()
                .iter()
                .any(|entry| entry.strong_count() > 0)
        });
        if !waiting {
            window.contended.set(false);
            return;
        }
        while let Some(key) = self.idle(|page| page.profile.name().is_some()) {
            self.close(&key);
        }
    }

    pub(super) fn profile_retry(&mut self) -> bool {
        self.release_idle_profiles();
        self.profiles
            .as_ref()
            .is_some_and(|window| window.retry.replace(false))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::browser::{
            room::{CREATES_PER_MOD, Retry},
            tests::element,
        },
        std::sync::atomic::{AtomicUsize, Ordering},
    };

    fn with(id: &str, profile: &str) -> Browser {
        let mut element = element(id, None);
        element.profile = Some(profile.to_owned());
        element
    }

    fn window() -> (Browsers, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut browsers = Browsers::new(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        }));
        browsers.profiles = Some(Window::new(browsers.wake.clone()));
        (browsers, calls)
    }

    #[test]
    fn a_page_waits_for_those_with_another_profile() {
        let (mut browsers, wakes) = window();
        let (mine, agent) = (with("a", "mine"), with("b", "agent"));
        browsers.open("docs", &mine).unwrap();
        browsers.open("docs", &element("shared", None)).unwrap();
        browsers.open("docs", &with("c", "mine")).unwrap();
        assert!(browsers.open("docs", &agent).is_err());
        assert!(browsers.open("other", &with("b", "mine")).is_err());
        assert_eq!(browsers.pages().1, Retry::None);
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
        browsers.pages();
        assert!(browsers.profile_retry());
        browsers.open("docs", &agent).unwrap();
        browsers.open("docs", &with("b", "mine")).unwrap();
    }

    #[test]
    fn the_last_page_wakes_another_main_window_once() {
        let (mut first, _) = window();
        let (mut second, wakes) = window();
        let held = first.open("docs", &with("a", "mine")).unwrap();
        let other = with("a", "agent");
        for _ in 0..2 {
            assert!(second.open("docs", &other).is_err());
        }
        drop(first);
        assert_eq!(wakes.load(Ordering::Relaxed), 0);
        drop(held);
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert!(second.profile_retry());
        assert!(!second.profile_retry());
        second.open("docs", &other).unwrap();
    }

    #[test]
    fn an_idle_window_releases_its_hidden_profile_on_request() {
        let (mut first, wakes) = window();
        let (mut second, _) = window();
        first.open("docs", &with("a", "mine")).unwrap();
        first.pages();
        first.pages();
        let other = with("a", "agent");
        assert!(second.open("docs", &other).is_err());
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert!(!first.profile_retry());
        assert!(second.profile_retry());
        second.open("docs", &other).unwrap();
    }

    #[test]
    fn a_new_holder_also_releases_idle_pages_for_an_existing_waiter() {
        let (mut first, _) = window();
        let (mut second, _) = window();
        let (mut third, _) = window();
        let a = with("a", "mine");
        first.open("docs", &a).unwrap();
        assert!(second.open("other", &a).is_err());
        third.open("docs", &a).unwrap();
        drop(first);
        assert!(!second.profile_retry());
        third.pages();
        third.pages();
        assert!(second.profile_retry());
    }

    #[test]
    fn rate_limited_creation_cannot_evict_a_profile() {
        let (mut browsers, _) = window();
        browsers.open("docs", &with("a", "mine")).unwrap();
        browsers.pages();
        browsers.pages();
        for _ in 0..CREATES_PER_MOD {
            browsers.room.record_create("churn");
        }
        let refused = browsers.open("churn", &with("b", "agent"));
        assert!(refused.is_err_and(|error| error.contains("too many pages")));
        assert!(browsers.pages.contains_key("docs/a"));
        assert!(matches!(browsers.pages().1, Retry::At(_)));
    }
}
