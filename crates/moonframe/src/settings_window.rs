//! The app's Settings: what it is connected to and who may read it, and its
//! plugins. The host owns this window, not a mod, so nothing an agent wrote
//! can let itself read an account, or pass for this.

use {
    crate::{actions::Dismiss, paths::Folders, plugins_window::PluginsWindow},
    connections::ConnectionsPage,
    gpui_kit::{
        component::{ActiveTheme as _, Icon, Root},
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_connections::Connections,
    std::path::PathBuf,
};

mod connections;

const WIDTH: f32 = 860.;
const HEIGHT: f32 = 560.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    // keep-sorted start
    Connections,
    Plugins,
    // keep-sorted end
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Connections => "Connections",
            Self::Plugins => "Plugins",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Connections => "icons/link.svg",
            Self::Plugins => "icons/plug.svg",
        }
    }
}

/// The window and what it shows, to raise it at another page.
pub(crate) type Opened = (WindowHandle<Root>, WeakEntity<SettingsWindow>);

pub(crate) struct SettingsWindow {
    page: Page,
    folders: Folders,
    /// A list of plugins to read instead of the published one.
    list: Option<PathBuf>,
    connections: Entity<ConnectionsPage>,
    /// Made when first shown, as it fetches its list.
    plugins: Option<Entity<PluginsWindow>>,
    focus: FocusHandle,
}

impl SettingsWindow {
    pub(crate) fn open(
        page: Page,
        connections: Connections,
        folders: Folders,
        list: Option<PathBuf>,
        then: impl FnOnce(Option<Opened>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let options = WindowOptions {
            focus: !crate::background(),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(680.), px(400.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Settings".into()),
                ..Default::default()
            }),
            app_id: Some(crate::app_id()),
            ..Default::default()
        };
        let made = std::rc::Rc::new(std::cell::RefCell::new(None));
        let making = made.clone();
        crate::opening::window(
            options,
            move |window, cx| {
                let view = cx.new(|cx| Self::new(page, connections, folders, list, window, cx));
                *making.borrow_mut() = Some(view.downgrade());
                cx.new(|cx| Root::new(view, window, cx))
            },
            move |opened, cx| {
                let opened =
                    opened.inspect_err(|error| tracing::warn!("cannot open the settings: {error}"));
                then(opened.ok().zip(made.take()), cx);
            },
            cx,
        );
    }

    fn new(
        page: Page,
        connections: Connections,
        folders: Folders,
        list: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            page,
            folders,
            list,
            connections: cx.new(|cx| ConnectionsPage::new(connections, cx)),
            plugins: None,
            focus: cx.focus_handle(),
        };
        this.show(page, window, cx);
        this
    }

    pub(crate) fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        match (page, &self.plugins) {
            (Page::Connections, _) => self.focus.focus(window, cx),
            (Page::Plugins, Some(plugins)) => {
                plugins.update(cx, |plugins, cx| plugins.focus_search(window, cx));
            },
            // It takes the focus as it is made.
            (Page::Plugins, None) => {
                let (folders, list) = (self.folders.clone(), self.list.clone());
                self.plugins = Some(cx.new(|cx| PluginsWindow::new(folders, list, window, cx)));
            },
        }
        cx.notify();
    }

    fn navigation(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        // A sealed app keeps the plugins it was built with.
        let pages = [Page::Connections, Page::Plugins]
            .into_iter()
            .filter(|page| *page != Page::Plugins || !cfg!(feature = "sealed"));
        div()
            .flex_none()
            .w(px(180.))
            .h_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .children(pages.map(|page| {
                let shown = page == self.page;
                div()
                    .id(page.label())
                    .debug_selector(move || format!("settings-{}", page.label()))
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(8.))
                    .when(shown, |row| row.bg(theme.list_active))
                    .when(!shown, |row| row.hover(|row| row.bg(theme.list_hover)))
                    .child(
                        Icon::default()
                            .path(page.icon())
                            .size(px(15.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(page.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show(page, window, cx);
                    }))
            }))
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let page: AnyElement = match (self.page, &self.plugins) {
            (Page::Plugins, Some(plugins)) => plugins.clone().into_any_element(),
            _ => self.connections.clone().into_any_element(),
        };
        div()
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                // Escape says no to an open question before it closes.
                let answered = this.page == Page::Connections
                    && this.connections.update(cx, ConnectionsPage::dismiss);
                if !answered {
                    window.remove_window();
                }
            }))
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .child(self.navigation(cx))
            .child(div().flex_1().min_w_0().h_full().child(page))
    }
}
