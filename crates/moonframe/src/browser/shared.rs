//! A `ui.browser` page as `moonkit-page`'s [`Page`](moonkit_page::Page): what
//! an agent reads, works and takes pictures of. macOS, so far.
//!
//! Only a web page with a `profile` of its own can be: one without is signed
//! in where the person is. Nor can one that shows a file of theirs, a
//! `ui.document`, which runs no scripts, or a folder app, its mod's own.

use {
    moonframe_shared_page::{WebKitPage, refuse},
    moonkit_page::{Abilities, Done, Error, Rect, Scripts},
    objc2::MainThreadMarker,
    std::{
        cell::{Cell, OnceCell},
        rc::Rc,
        sync::atomic::Ordering,
    },
};

/// The page's view as agents work it, made the first time one does.
#[derive(Default)]
pub(crate) struct Shared(Rc<View>);

#[derive(Default)]
struct View {
    page: OnceCell<WebKitPage>,
    /// Whether the document it shows is a file. `Page::local` says where the
    /// page is sent, before it gets there.
    file: Cell<bool>,
}

impl Shared {
    /// To call with the address of another document as the view shows it. The
    /// view keeps it, so it keeps nothing of the view.
    pub(super) fn leaving(&self) -> impl Fn(&str) + 'static {
        let view = Rc::downgrade(&self.0);
        move |url| {
            let Some(view) = view.upgrade() else {
                return;
            };
            view.file.set(moonframe_core::is_file_url(url));
            if let Some(page) = view.page.get() {
                page.left();
            }
        }
    }
}

impl super::Page {
    fn is_shared(&self) -> bool {
        self.folder.is_none()
            && self.document.is_none()
            && !self.profile.store.shared()
            // Neither the document it is sent to nor the one it shows.
            && !self.local.load(Ordering::Relaxed)
            && !(self.native.borrow().as_ref()).is_some_and(|native| native.shared.0.file.get())
    }

    /// Asks the page's view, or answers why there is none to ask.
    fn ask<T: 'static>(&self, done: Done<T>, ask: impl FnOnce(&WebKitPage, Done<T>)) {
        if !self.is_shared() {
            return refuse(done, Error::Unsupported);
        }
        let native = self.native.borrow();
        let (Some(native), Some(main)) = (native.as_ref(), MainThreadMarker::new()) else {
            return refuse(done, Error::Engine("the page is not open yet".into()));
        };
        let page = native
            .shared
            .0
            .page
            .get_or_init(|| WebKitPage::new(native.web_view(), main));
        ask(page, done);
    }
}

impl moonkit_page::Page for super::Page {
    fn abilities(&self) -> Abilities {
        Abilities {
            pictures: self.is_shared(),
            scripts: Scripts::Isolated,
        }
    }

    fn evaluate(&self, script: &str, done: Done<String>) {
        self.ask(done, |page, done| page.evaluate(script, done));
    }

    fn capture(&self, area: Option<Rect>, done: Done<Vec<u8>>) {
        self.ask(done, |page, done| page.capture(area, done));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::browser::{Browsers, Page, tests::element},
        moonkit_page::Page as _,
        std::{cell::RefCell, sync::Arc},
    };

    /// What a read and a picture of `page` answer. No test is on the main
    /// thread, where a refusal would come later.
    fn asked(page: &Page) -> [String; 2] {
        let answers = Rc::new(RefCell::new(Vec::new()));
        let (read, picture) = (answers.clone(), answers.clone());
        page.evaluate(
            "''",
            Box::new(move |answer| read.borrow_mut().push(format!("{:?}", answer.err()))),
        );
        page.capture(
            None,
            Box::new(move |answer| picture.borrow_mut().push(format!("{:?}", answer.err()))),
        );
        answers.take().try_into().unwrap()
    }

    #[test]
    fn only_a_web_page_with_a_profile_is_an_agents_to_work() {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        let mut own = element("own", Some("https://a.test/"));
        own.profile = Some("agent".to_owned());
        let page = browsers.open("docs", &own).unwrap();
        assert!(page.abilities().pictures);
        // Allowed, and no view yet to ask.
        for answer in asked(&page) {
            assert!(answer.contains("Engine"), "{answer}");
        }

        // One of its own mod's files, shown there, is no web page.
        page.local.store(true, Ordering::Relaxed);
        let signed_in = browsers
            .open("docs", &element("mine", Some("https://a.test/")))
            .unwrap();
        let mut folder = element("folder", None);
        folder.folder = Some(std::env::temp_dir());
        folder.profile = Some("agent".to_owned());
        let folder = browsers.open("docs", &folder).unwrap();
        for page in [page, signed_in, folder] {
            assert!(!page.abilities().pictures);
            assert_eq!(asked(&page), ["Some(Unsupported)", "Some(Unsupported)"]);
        }
    }

    #[test]
    fn a_view_that_is_gone_is_not_kept_to_hear_of_leaving() {
        let shared = Shared::default();
        let leaving = shared.leaving();
        leaving("https://a.test/");
        assert_eq!(Rc::strong_count(&shared.0), 1);
        drop(shared);
        leaving("https://b.test/");
    }

    #[test]
    fn a_file_is_one_until_another_document_shows() {
        let shared = Shared::default();
        let shows = shared.leaving();
        for (url, file) in [("file:///tmp/a.html", true), ("https://a.test/", false)] {
            shows(url);
            assert_eq!(shared.0.file.get(), file, "{url}");
        }
    }
}
