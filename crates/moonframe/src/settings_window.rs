//! The app's Settings: the pages the app brings, what it is connected to and
//! who may read it, and its plugins. The host owns this window, not a mod, so
//! nothing an agent wrote can let itself read an account, or pass for this.
//!
//! An app's page is one of its own mods with `region = "settings"`, named in
//! the navigation by its `tab`. A package's or the user's mod is never one:
//! a plugin's shows within Plugins, under a header the host draws. The app's
//! page named [`ADD`] is not in the navigation either: Connections' Add shows
//! it, under what the host itself knows how to connect.

use {
    crate::{
        actions::Dismiss,
        app::{MoonframeApp, window_state},
        paths::Folders,
        plugins_window::PluginsWindow,
        window_bar::{self, WindowBar},
    },
    connections::{AddAsked, ConnectionsPage},
    gpui_kit::{
        component::{ActiveTheme as _, Icon, Root},
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_connections::Connections,
    moonframe_core::Titlebar,
    std::path::PathBuf,
};

mod connections;

const WIDTH: f32 = 860.;
const HEIGHT: f32 = 560.;

/// The app's page of what can be connected.
const ADD: &str = "settings-connections";

/// Whether the app's settings mod `name` is drawn inside a host page rather
/// than as its own entry in the navigation.
pub(crate) fn is_embedded(name: &str) -> bool {
    matches!(name, ADD | crate::plugins_window::EXTRA)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    // keep-sorted start
    /// What can be connected, from Connections.
    Add,
    /// The app's mod of this name.
    App(SharedString),
    Connections,
    Plugins,
    /// The settings an installed plugin brings, in its mod of this name.
    PluginSettings(SharedString),
    // keep-sorted end
}

/// What the navigation shows of a page the app brings.
#[derive(PartialEq)]
pub(crate) struct AppPage {
    pub(crate) name: SharedString,
    pub(crate) title: SharedString,
    pub(crate) icon: SharedString,
}

impl Page {
    /// What agents call it: its mod, or a name no mod can have.
    pub(crate) fn reference(&self) -> &str {
        match self {
            Self::App(name) => name,
            Self::Add | Self::Connections => "app:connections",
            Self::PluginSettings(_) | Self::Plugins => "app:plugins",
        }
    }

    /// Its name and icon in the navigation, for one the host draws.
    fn shown(&self) -> (&'static str, &'static str) {
        match self {
            Self::PluginSettings(_) | Self::Plugins => ("Plugins", "icons/layout-dashboard.svg"),
            Self::Add | Self::App(_) | Self::Connections => ("Connections", "icons/link.svg"),
        }
    }
}

/// The window and what it shows, to raise it at another page.
pub(crate) type Opened = (WindowHandle<Root>, WeakEntity<SettingsWindow>);

pub(crate) struct SettingsWindow {
    page: Page,
    /// The app whose pages these are.
    app: Option<Entity<MoonframeApp>>,
    /// The main window of that app.
    main: Option<WindowId>,
    /// Agents were at work here in the last frame.
    presents: bool,
    /// The navigation reaches the window's top and a bar over the page names
    /// it, rather than the system's bar over both.
    barred: bool,
    /// The app's pages as the navigation last had them.
    listed: Vec<AppPage>,
    /// The sidebar entries, sorted alphanumerically once per `listed` change.
    nav: Vec<(Page, SharedString, SharedString)>,
    /// The app's page that was told it shows.
    showing: Option<SharedString>,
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
        app: Option<Entity<MoonframeApp>>,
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
            app_id: Some(crate::app_id()),
            ..Default::default()
        };
        let barred = app.as_ref().is_some_and(|app| app.read(cx).bars_windows());
        let options = window_bar::framed("Settings", barred, options);
        let made = std::rc::Rc::new(std::cell::RefCell::new(None));
        let making = made.clone();
        crate::opening::window(
            options,
            move |window, cx| {
                let view =
                    cx.new(|cx| Self::new(page, app, connections, folders, list, window, cx));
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
        app: Option<Entity<MoonframeApp>>,
        connections: Connections,
        folders: Folders,
        list: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = window.window_handle().window_id();
        if let Some(app) = &app {
            // The app changes as a chat streams: draw only for what shows of
            // it here, one of its pages or their names in the navigation.
            cx.observe(app, move |this, app, cx| {
                let listed = app.read(cx).settings_pages();
                let changed = listed != this.listed;
                if changed {
                    this.nav = build_nav(&listed);
                    this.listed = listed;
                }
                let presents = this.presents || app.read(cx).presence.is_in(Some(id));
                if matches!(this.page, Page::Add | Page::App(_)) || changed || presents {
                    cx.notify();
                }
            })
            .detach();
        }
        cx.on_release(move |this: &mut Self, cx| {
            this.leave(cx);
            if let Some(app) = &this.app {
                app.update(cx, |app, _| app.host_window_closing(id));
            }
        })
        .detach();
        let listed = app.as_ref().map(|app| app.read(cx).settings_pages());
        let barred = app.as_ref().is_some_and(|app| app.read(cx).bars_windows());
        let connections = cx.new(|cx| ConnectionsPage::new(connections, barred, cx));
        // Add draws its rows itself, in this window's own view.
        cx.observe(&connections, |this, _, cx| {
            if this.page == Page::Add {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&connections, window, |this, _, asked, window, cx| {
            let page = match asked {
                AddAsked::Open => Page::Add,
                AddAsked::Done => Page::Connections,
            };
            this.show(page, window, cx);
        })
        .detach();
        // What they are can change where no service hears of it, as calendars
        // allowed in System Settings: coming back to the window reads them again.
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && matches!(this.page, Page::Add | Page::Connections) {
                this.connections.update(cx, ConnectionsPage::read);
            }
        })
        .detach();
        let listed = listed.unwrap_or_default();
        let nav = build_nav(&listed);
        let mut this = Self {
            page: page.clone(),
            main: app.as_ref().map(|app| app.read(cx).main_window_id()),
            presents: false,
            app,
            barred,
            listed,
            nav,
            showing: None,
            folders,
            list,
            connections,
            plugins: None,
            focus: cx.focus_handle(),
        };
        this.show(page, window, cx);
        this
    }

    /// Whether the pages are `app`'s.
    pub(crate) fn belongs_to(&self, app: &Entity<MoonframeApp>) -> bool {
        self.app.as_ref() == Some(app)
    }

    pub(crate) fn main_window(&self) -> Option<WindowId> {
        self.main
    }

    /// The page that shows, as the navigation has it.
    #[cfg(any(feature = "acp", feature = "chat"))]
    pub(crate) fn row(&self) -> Page {
        match &self.page {
            Page::Add => Page::Connections,
            page => page.clone(),
        }
    }

    pub(crate) fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let page = match page {
            Page::App(name) if name == ADD => Page::Add,
            Page::App(name) if name == crate::plugins_window::EXTRA => Page::Plugins,
            page => page,
        };
        if let Some(app) = &self.app {
            let id = window.window_handle().window_id();
            app.read(cx).presence.turned(Some(id));
        }
        // A plugin's settings are a page within Plugins.
        self.page = match &page {
            Page::PluginSettings(_) => Page::Plugins,
            page => page.clone(),
        };
        if self.showing.as_ref().is_some_and(|shown| match &page {
            Page::Add => shown != ADD,
            page => *page != Page::App(shown.clone()),
        }) {
            self.leave(cx);
        }
        match page {
            Page::Add => {
                self.hide_plugins(cx);
                self.focus.focus(window, cx);
                self.connections.update(cx, ConnectionsPage::enter_add);
                if self.adds(cx) {
                    self.enter(ADD.into(), window, cx);
                }
            },
            Page::App(name) => {
                self.hide_plugins(cx);
                self.focus.focus(window, cx);
                self.enter(name, window, cx);
            },
            Page::Connections => {
                self.hide_plugins(cx);
                self.focus.focus(window, cx);
                self.connections.update(cx, ConnectionsPage::enter);
            },
            Page::Plugins => {
                let plugins = self.plugins(window, cx);
                plugins.update(cx, |plugins, cx| plugins.show_list(window, cx));
            },
            Page::PluginSettings(name) => {
                let plugins = self.plugins(window, cx);
                plugins.update(cx, |plugins, cx| plugins.ask_page(&name, window, cx));
            },
        }
        cx.notify();
    }

    fn plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PluginsWindow> {
        if let Some(plugins) = &self.plugins {
            return plugins.clone();
        }
        let (app, folders, list) = (self.app.clone(), self.folders.clone(), self.list.clone());
        let plugins = cx.new(|cx| PluginsWindow::new(app, folders, list, window, cx).within());
        self.plugins = Some(plugins.clone());
        plugins
    }

    /// Ends the plugin's settings another page takes the place of.
    fn hide_plugins(&self, cx: &mut Context<Self>) {
        if let Some(plugins) = &self.plugins {
            plugins.update(cx, |plugins, cx| plugins.hide(cx));
        }
    }

    /// Tells the app's page `name` that it shows, as a mod's own window does.
    fn enter(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(app) = &self.app {
            let state = window_state(Titlebar::System, window, cx);
            app.update(cx, |app, cx| app.sync_mod_window(&name, Some(state), cx));
            self.showing = Some(name);
        }
    }

    /// Whether the app brings a page of what can be connected.
    fn adds(&self, cx: &App) -> bool {
        (self.app.as_ref())
            .is_some_and(|app| (app.read(cx).settings_pages().iter()).any(|page| page.name == ADD))
    }

    fn leave(&mut self, cx: &mut App) {
        if let (Some(app), Some(name)) = (&self.app, self.showing.take()) {
            app.update(cx, |app, cx| app.sync_mod_window(&name, None, cx));
        }
    }

    /// The app's page, its popovers and overlays kept off the host's bar.
    fn within_bar(&self, content: AnyElement) -> AnyElement {
        if !self.barred {
            return content;
        }
        crate::render::confine(content).into_any_element()
    }

    /// What the bar over the page calls it.
    fn title(&self) -> SharedString {
        match &self.page {
            Page::App(name) => (self.listed.iter())
                .find(|page| page.name == *name)
                .map_or_else(|| "Settings".into(), |page| page.title.clone()),
            page => page.shown().0.into(),
        }
    }

    fn navigation(&self, barred: bool, window: &Window, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let id = window.window_handle().window_id();
        let presence = self.app.as_ref().map(|app| &app.read(cx).presence);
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
            .when(barred, |side| {
                // Under the traffic lights, over the padding.
                side.pt_0()
                    .child(div().mx(px(-12.)).child(WindowBar::over_sidebar()))
            })
            .children(self.nav.iter().map(|(page, label, icon)| {
                let shown =
                    *page == self.page || (*page == Page::Connections && self.page == Page::Add);
                let selector = format!("settings-{label}");
                let page = page.clone();
                let spots =
                    presence.map(|presence| presence.page_spots(Some(id), page.reference()));
                let spots = spots.filter(|spots| !spots.is_empty());
                div()
                    .id(label.clone())
                    .debug_selector(move || selector)
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(8.))
                    .when(shown, |row| row.bg(theme.foreground.opacity(0.08)))
                    .when(!shown, |row| row.hover(|row| row.bg(theme.list_hover)))
                    .child(
                        Icon::default()
                            .path(icon.clone())
                            .size(px(15.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(label.clone())
                    // Agents show the way here.
                    .children(spots.map(|spots| {
                        let place = move |bounds, _: &mut Window, _: &mut App| {
                            for spot in &spots {
                                spot.put(bounds, Corners::all(px(8.)));
                            }
                        };
                        canvas(place, |_, (), _, _| {}).absolute().inset_0()
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show(page.clone(), window, cx);
                    }))
            }))
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A reload can change where a mod comes from while its page shows.
        if let (Page::App(name), Some(app)) = (&self.page, &self.app)
            && !(app.read(cx).settings_pages().iter()).any(|page| page.name == *name)
        {
            self.leave(cx);
            self.page = Page::Connections;
            self.connections.update(cx, ConnectionsPage::read);
        }
        let mut pages = Vec::new();
        let adds = self.page == Page::Add && self.adds(cx);
        let page: AnyElement = match (&self.page, &self.plugins, &self.app) {
            (Page::Add, _, app) => {
                let content = app.as_ref().filter(|_| adds).map(|app| {
                    let (content, animating, browsed) =
                        app.update(cx, |app, cx| app.mod_window_content(ADD, window, cx));
                    if animating {
                        window.request_animation_frame();
                    }
                    pages = browsed;
                    self.within_bar(content)
                });
                (self.connections)
                    .update(cx, |page, cx| page.adding(content, cx))
                    .into_any_element()
            },
            (Page::App(name), _, Some(app)) => {
                let (content, animating, browsed) =
                    app.update(cx, |app, cx| app.mod_window_content(name, window, cx));
                if animating {
                    window.request_animation_frame();
                }
                pages = browsed;
                self.within_bar(content)
            },
            (Page::Plugins, Some(plugins), _) => plugins.clone().into_any_element(),
            _ => self.connections.clone().into_any_element(),
        };
        let barred = window_bar::shown(self.barred, window);
        let presence = (self.app.as_ref())
            .and_then(|app| app.update(cx, |app, cx| app.presence_layer(window, cx)));
        self.presents = presence.is_some();
        let theme = cx.theme();
        div()
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if let Some(app) = &this.app {
                    app.update(cx, |app, cx| app.agents_pressed(event, window, cx));
                }
            }))
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.page == Page::Add {
                    this.show(Page::Connections, window, cx);
                    return;
                }
                // Escape says no to an open question before it closes.
                let answered = this.page == Page::Connections
                    && this.connections.update(cx, ConnectionsPage::dismiss);
                if !answered {
                    window.remove_window();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .child(self.navigation(barred, window, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .when(barred, |side| {
                        side.child(WindowBar::over_page(self.title()))
                    })
                    .child(div().flex_1().min_h_0().flex().flex_col().child(page)),
            )
            .children(presence)
            .child(crate::browser::presenter(pages))
    }
}

/// The pages of `app`'s Settings as its navigation lists them.
#[cfg(any(feature = "acp", feature = "chat"))]
pub(crate) fn navigation(app: &MoonframeApp) -> Vec<(Page, SharedString, SharedString)> {
    build_nav(&app.settings_pages())
}

/// Builds the sidebar navigation entries sorted alphanumerically by label.
/// Called only when `listed` changes, not on every frame.
fn build_nav(listed: &[AppPage]) -> Vec<(Page, SharedString, SharedString)> {
    let app = listed
        .iter()
        .filter(|page| !is_embedded(&page.name))
        .map(|page| {
            (
                Page::App(page.name.clone()),
                page.title.clone(),
                page.icon.clone(),
            )
        });
    // A sealed app keeps the plugins it was built with.
    let host = [Page::Connections, Page::Plugins]
        .into_iter()
        .filter(|page| *page != Page::Plugins || !cfg!(feature = "sealed"))
        .map(|page| {
            let (label, icon) = page.shown();
            (page, SharedString::from(label), SharedString::from(icon))
        });
    let mut items: Vec<_> = app.chain(host).collect();
    items.sort_by(|(_, a, _), (_, b, _)| cmp_alphanumeric(a, b));
    items
}

/// Compares labels alphanumerically (case-insensitive, with numeric runs
/// ordered by value so `"2"` comes before `"10"`).
fn cmp_alphanumeric(a: &str, b: &str) -> std::cmp::Ordering {
    let mut left = a;
    let mut right = b;
    while let (Some(lc), Some(rc)) = (left.chars().next(), right.chars().next()) {
        if lc.is_ascii_digit() && rc.is_ascii_digit() {
            let (l_num, l_rest) = split_digits(left);
            let (r_num, r_rest) = split_digits(right);
            let l_trimmed = l_num.trim_start_matches('0');
            let r_trimmed = r_num.trim_start_matches('0');
            let order = l_trimmed
                .len()
                .cmp(&r_trimmed.len())
                .then_with(|| l_trimmed.cmp(r_trimmed));
            if order != std::cmp::Ordering::Equal {
                return order;
            }
            left = l_rest;
            right = r_rest;
        } else {
            let order = lc.to_lowercase().cmp(rc.to_lowercase());
            if order != std::cmp::Ordering::Equal {
                return order;
            }
            left = &left[lc.len_utf8()..];
            right = &right[rc.len_utf8()..];
        }
    }
    left.is_empty()
        .cmp(&right.is_empty())
        .reverse()
        .then_with(|| a.cmp(b))
}

fn split_digits(text: &str) -> (&str, &str) {
    let end = text
        .find(|ch: char| !ch.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(end)
}

#[cfg(test)]
mod tests {
    use super::cmp_alphanumeric;

    #[test]
    fn navigation_labels_sort_alphanumerically() {
        let mut labels = [
            "General",
            "Interface",
            "Environment",
            "Security",
            "Chats",
            "Connections",
            "Plugins",
        ];
        labels.sort_by(|a, b| cmp_alphanumeric(a, b));
        assert_eq!(labels, [
            "Chats",
            "Connections",
            "Environment",
            "General",
            "Interface",
            "Plugins",
            "Security",
        ]);

        let mut numbered = ["Item 10", "item 2", "Item 1", "Item 02"];
        numbered.sort_by(|a, b| cmp_alphanumeric(a, b));
        assert_eq!(numbered, ["Item 1", "Item 02", "item 2", "Item 10"]);
    }
}
