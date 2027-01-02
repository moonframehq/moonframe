//! The Plugins page in a window of the app's own: an app that has its own
//! Settings shows it there, and Moonframe's **Plugins…** goes there too
//! ([`crate::Moonframe::plugins_in_settings`]).

use {
    crate::{app::front_app, packages::plugins, plugins_window::PluginsWindow},
    gpui_kit::*,
    std::{cell::RefCell, path::PathBuf, rc::Rc},
};

/// Opens the app's Settings on its Plugins page, or on the settings the
/// plugin's mod of this name draws.
type Open = Rc<dyn Fn(Option<&str>, &mut App)>;

thread_local! {
    static HOST: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// Makes `open` what shows the plugins from now on.
pub(crate) fn set(open: Open) {
    HOST.with_borrow_mut(|host| *host = Some(open));
}

/// Has the app show its plugins, or the settings of the one whose mod is
/// `page`, once what goes on is done; false when it has no place for them.
pub(crate) fn open_in_host(page: Option<&str>, cx: &mut App) -> bool {
    let Some(open) = HOST.with_borrow(Clone::clone) else {
        return false;
    };
    let page = page.map(str::to_owned);
    cx.defer(move |cx| open(page.as_deref(), cx));
    true
}

/// The Plugins page: what is installed, on or off, with each one's settings,
/// the reviewed list, and installing from a Git repository. A view for the
/// app's own Settings window, whose root must be
/// `gpui_kit::component::Root`.
pub struct PluginsPage {
    page: Entity<PluginsWindow>,
}

impl PluginsPage {
    /// The page, on its list; none in a sealed build, which keeps the plugins
    /// it was built with, or before a main window is open.
    pub fn new(window: &mut Window, cx: &mut App) -> Option<Entity<Self>> {
        Self::on(plugins::list_file(), window, cx)
    }

    /// The page, on the plugins in `list` if one is named.
    pub(crate) fn on(
        list: Option<PathBuf>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        if cfg!(feature = "sealed") {
            return None;
        }
        let app = front_app(cx)?;
        let folders = app.read(cx).folders().clone();
        let page = cx.new(|cx| PluginsWindow::new(Some(app), folders, list, window, cx).within());
        Some(cx.new(|_| Self { page }))
    }

    /// Shows the list, or the settings the plugin's mod `page` draws: as the
    /// app's Settings turns to this page.
    pub fn show(&self, page: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.page.update(cx, |plugins, cx| match page {
            Some(page) => plugins.ask_page(page, window, cx),
            None => plugins.show_list(window, cx),
        });
    }

    /// Ends what a plugin drew here: as the app's Settings turns to another
    /// page and keeps this one.
    pub fn hide(&self, cx: &mut Context<Self>) {
        self.page.update(cx, PluginsWindow::hide);
    }
}

impl Render for PluginsPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

/// No app shows its plugins itself any more, as the tests share a thread.
#[cfg(all(test, unix, feature = "markdown", not(feature = "sealed")))]
pub(crate) fn forget() {
    HOST.with_borrow_mut(Option::take);
}
