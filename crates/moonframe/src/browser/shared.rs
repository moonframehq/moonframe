//! A `ui.browser` page as `moonkit-page`'s [`Page`](moonkit_page::Page): what
//! an agent reads, works and takes pictures of. macOS, so far.
//!
//! Only a web page can be: a `ui.document` runs no scripts, and a folder app
//! is its mod's own.

use {
    moonframe_shared_page::{WebKitPage, refuse},
    moonkit_page::{Abilities, Done, Error, Rect, Scripts},
    objc2::MainThreadMarker,
    std::cell::OnceCell,
};

/// The page's view as agents work it, made the first time one does.
#[derive(Default)]
pub(crate) struct Shared(OnceCell<WebKitPage>);

impl Shared {
    /// The view shows another document.
    pub(super) fn left(&self) {
        if let Some(page) = self.0.get() {
            page.left();
        }
    }
}

impl super::Page {
    fn is_web(&self) -> bool {
        self.folder.is_none() && self.document.is_none()
    }

    /// Asks the page's view, or answers why there is none to ask.
    fn ask<T: 'static>(&self, done: Done<T>, ask: impl FnOnce(&WebKitPage, Done<T>)) {
        if !self.is_web() {
            return refuse(done, Error::Unsupported);
        }
        let native = self.native.borrow();
        let (Some(native), Some(main)) = (native.as_ref(), MainThreadMarker::new()) else {
            return refuse(done, Error::Engine("the page is not open yet".into()));
        };
        let page = native
            .shared
            .0
            .get_or_init(|| WebKitPage::new(native.web_view(), main));
        ask(page, done);
    }
}

impl moonkit_page::Page for super::Page {
    fn abilities(&self) -> Abilities {
        Abilities {
            pictures: self.is_web(),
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
