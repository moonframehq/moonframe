//! The settings a plugin brings: its own mod of the `settings` region, in
//! place of the list, and whether agents use its tools without asking. The host draws the header, with the plugin's name,
//! where it is from and what it reaches, so the page cannot pass for the app's.

use {super::*, crate::app::window_state, moonframe_core::Titlebar, std::rc::Rc};

/// The app's own mod drawn above the plugin list, if the app ships one.
pub(crate) const EXTRA: &str = "settings-plugins";

/// Which plugin's settings show.
#[derive(Default)]
pub(super) struct Page {
    /// The plugin, by its id.
    pub(super) plugin: Option<String>,
    /// A mod whose page was asked for before the installed ones were read.
    asked: Option<String>,
    /// The mod that was told it shows (a plugin's settings, or [`EXTRA`]).
    pub(super) showing: Option<String>,
    /// The zoom it was told of: at another the window's size reads otherwise.
    zoomed: f32,
    /// The window a mod's view was last drawn in, until it is not.
    drawn: Option<WindowId>,
    /// Whether the header's menu is open, which drops over the page.
    menu: bool,
    /// True while another Settings page shows instead of Plugins.
    pub(super) hidden: bool,
    /// Hears the app draw, only while a page of its mods shows.
    heard: Option<Subscription>,
}

/// A mod's view, and the web pages in it.
type Content = (AnyElement, Vec<Rc<crate::browser::Page>>);

impl PluginsWindow {
    /// The mod that draws the settings of `plugin`, if it brings one.
    fn settings_of(&self, plugin: &Plugin, cx: &App) -> Option<String> {
        let app = self.app.as_ref()?.upgrade()?;
        app.read(cx)
            .plugin_settings(&plugin.folder)
            .map(str::to_owned)
    }

    /// Whether `plugin` gives agents tools now.
    fn gives_tools(&self, plugin: &Plugin, cx: &App) -> bool {
        let app = self.app.as_ref().and_then(WeakEntity::upgrade);
        app.is_some_and(|app| app.read(cx).plugin_gives_tools(&plugin.folder))
    }

    /// The button in a plugin's row that opens its settings.
    pub(super) fn settings_button(
        &self,
        index: usize,
        plugin: &Plugin,
        title: &str,
        cx: &Context<Self>,
    ) -> Option<Button> {
        if self.settings_of(plugin, cx).is_none() && !self.gives_tools(plugin, cx) {
            return None;
        }
        let id = plugin.id.clone();
        Some(
            Button::new(("plugin-settings", index))
                .debug_selector(move || format!("plugin-settings-{index}"))
                .small()
                .ghost()
                .icon(Icon::default().path("icons/settings.svg"))
                .tooltip("Settings")
                .accessibility_label(format!("{title} settings"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_page(id.clone(), window, cx);
                })),
        )
    }

    fn open_page(&mut self, plugin: String, window: &mut Window, cx: &mut Context<Self>) {
        self.close_page(cx);
        self.page.plugin = Some(plugin);
        self.hear_app(cx);
        self.focus.focus(window, cx);
    }

    /// Opens the first settings there are, for a test that cannot click: a
    /// release build finds no element by its name. Returns whether they show.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let first = (self.installed.iter()).find(|plugin| self.settings_of(plugin, cx).is_some());
        if self.page.plugin.is_none()
            && let Some(id) = first.map(|plugin| plugin.id.clone())
        {
            self.open_page(id, window, cx);
        }
        self.page.drawn.is_some()
    }

    /// Shows the settings the mod `name` draws, once the plugins are read.
    #[cfg(feature = "connections")]
    pub(crate) fn ask_page(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_plugins(cx);
        self.page.asked = Some(name.to_owned());
        self.find_page(cx);
        self.focus.focus(window, cx);
    }

    /// Matches the page to what is installed now: finds the one asked for,
    /// and goes back to the list from one whose plugin is gone.
    pub(super) fn find_page(&mut self, cx: &mut Context<Self>) {
        if self.read
            && let Some(name) = self.page.asked.take()
        {
            let found = (self.installed.iter())
                .find(|plugin| self.settings_of(plugin, cx).as_ref() == Some(&name));
            self.page.plugin = found.map(|plugin| plugin.id.clone());
            self.hear_app(cx);
        }
        let gone = (self.page.plugin.as_ref())
            .is_some_and(|id| !self.installed.iter().any(|plugin| plugin.id == *id));
        if gone {
            self.close_page(cx);
        }
    }

    /// Whether the app itself ships a [`EXTRA`] mod to draw above the list.
    fn has_extra(&self, cx: &App) -> bool {
        let Some(app) = self.app.as_ref().and_then(WeakEntity::upgrade) else {
            return false;
        };
        app.read(cx).has_settings_page(EXTRA)
    }

    /// Keeps `page.heard` subscribed to `app` only while a mod of `app`'s
    /// actually shows here (never while hidden, filtered out by search, or
    /// behind a host question). Does not notify.
    pub(super) fn sync_heard(&mut self, cx: &mut Context<Self>) {
        let extra_shown = self.has_extra(cx) && self.search.read(cx).value().trim().is_empty();
        let needed = !self.page.hidden
            && self.question.is_none()
            && (self.page.plugin.is_some() || extra_shown);
        if !needed {
            self.page.heard = None;
        } else if self.page.heard.is_none() {
            self.page.heard = self
                .app
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .map(|app| cx.observe(&app, |_, _, cx| cx.notify()));
        }
    }

    /// The app changes as a chat streams: draw for it only while a page of
    /// its mods shows.
    pub(super) fn hear_app(&mut self, cx: &mut Context<Self>) {
        self.sync_heard(cx);
        self.notify_visible(cx);
    }

    #[cfg(all(
        test,
        unix,
        feature = "markdown",
        feature = "connections",
        not(feature = "sealed")
    ))]
    pub(crate) fn hears_app(&self) -> bool {
        self.page.heard.is_some()
    }

    /// Background reads may finish after Settings has switched pages.
    /// Keep their results for the next entry without waking the window.
    pub(super) fn notify_visible(&self, cx: &mut Context<Self>) {
        if !self.page.hidden {
            cx.notify();
        }
    }

    fn enter_plugins(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.page.hidden) {
            self.draw_pictures(cx);
            if std::mem::take(&mut self.catalogs_pending) {
                self.read_repositories(cx);
            } else {
                self.start_fetches(cx);
            }
        }
        self.close_page(cx);
    }

    /// Back to the list.
    pub(crate) fn show_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_plugins(cx);
        // What they keep may have grown since.
        self.measure(cx);
        self.focus_search(window, cx);
    }

    /// Settings switched to another page: stop hearing the app and leave any
    /// shown mod so nothing hidden redraws.
    #[cfg(feature = "connections")]
    pub(crate) fn hide(&mut self, cx: &mut Context<Self>) {
        self.leave_page(cx);
        self.waiting = None;
        self.page = Page {
            hidden: true,
            ..Page::default()
        };
        cx.notify();
    }

    pub(crate) fn close_page(&mut self, cx: &mut Context<Self>) {
        let hidden = self.page.hidden;
        self.leave_page(cx);
        self.page = Page {
            hidden,
            ..Page::default()
        };
        self.hear_app(cx);
    }

    /// The menu beside a plugin's switch opened or closed.
    pub(super) fn menu_changed(&mut self, open: bool, cx: &mut Context<Self>) {
        self.page.menu = open;
        cx.notify();
    }

    /// Tells the mod shown that it no longer is.
    pub(super) fn leave_page(&mut self, cx: &mut App) {
        self.undraw(cx);
        if let Some(name) = self.page.showing.take()
            && let Some(app) = self.app.as_ref().and_then(WeakEntity::upgrade)
        {
            app.update(cx, |app, cx| app.sync_mod_window(&name, None, cx));
        }
    }

    /// Has the app forget the view it drew here, and the keys it wants.
    pub(super) fn undraw(&mut self, cx: &mut App) {
        if let Some(id) = self.page.drawn.take()
            && let Some(app) = self.app.as_ref().and_then(WeakEntity::upgrade)
        {
            app.update(cx, |app, _| app.mod_left_window(id));
        }
    }

    /// Tells [`EXTRA`] that it shows above the plugin list.
    fn enter_extra(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.page.hidden || self.page.plugin.is_some() || !self.has_extra(cx) {
            return;
        }
        if self.page.showing.as_deref() == Some(EXTRA) {
            return;
        }
        self.leave_page(cx);
        self.page.showing = Some(EXTRA.to_owned());
        self.sync_page(window, cx);
    }

    /// The app's own [`EXTRA`] mod above the plugin list, if the app ships one.
    pub(super) fn extra(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Content> {
        if self.page.hidden || self.page.plugin.is_some() || !self.has_extra(cx) {
            return None;
        }
        if self.page.showing.as_deref() != Some(EXTRA) {
            cx.defer_in(window, |this, window, cx| this.enter_extra(window, cx));
        } else if self.page.zoomed != crate::zoom::scale() {
            cx.defer_in(window, |this, window, cx| this.sync_page(window, cx));
        }
        // Nothing of a mod's shows, or hears a key, beside a host question.
        if self.question.is_some() {
            self.undraw(cx);
            return None;
        }
        let app = self.app.as_ref()?.upgrade()?;
        let (content, animating, pages) =
            app.update(cx, |app, cx| app.mod_window_content(EXTRA, window, cx));
        if animating {
            window.request_animation_frame();
        }
        let id = window.window_handle().window_id();
        self.page.drawn = Some(id);
        crate::render::flatten(id, false);
        Some((content, pages))
    }

    /// Tells the mod shown that it is, as a mod's own window does.
    fn enter_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        let shown = (self.page.plugin.as_ref())
            .and_then(|id| self.installed.iter().find(|plugin| plugin.id == *id))
            .and_then(|plugin| self.settings_of(plugin, cx));
        if shown == self.page.showing {
            return;
        }
        self.leave_page(cx);
        self.page.showing = shown;
        self.sync_page(window, cx);
    }

    /// Tells the mod shown of its window: the size, and whether it is active.
    pub(super) fn sync_page(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(name) = &self.page.showing
            && let Some(app) = self.app.as_ref().and_then(WeakEntity::upgrade)
        {
            self.page.zoomed = crate::zoom::scale();
            let state = window_state(Titlebar::System, window, cx);
            app.update(cx, |app, cx| app.sync_mod_window(name, Some(state), cx));
        }
    }

    /// The settings that show in place of the list, if any do.
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let id = self.page.plugin.clone()?;
        let index = self.installed.iter().position(|plugin| plugin.id == id)?;
        let name = self.settings_of(&self.installed[index], cx);
        // It comes and goes with the plugin's switch.
        if name != self.page.showing {
            cx.defer_in(window, |this, window, cx| this.enter_page(window, cx));
        } else if name.is_some() && self.page.zoomed != crate::zoom::scale() {
            cx.defer_in(window, |this, window, cx| this.sync_page(window, cx));
        }
        let (content, pages) = match name {
            // Nothing of a plugin's shows, or hears a key, beside a question.
            Some(_) if self.question.is_some() => {
                self.undraw(cx);
                (div().into_any_element(), Vec::new())
            },
            Some(name) => self.page_content(&name, window, cx),
            None => {
                self.undraw(cx);
                (self.no_page(index, cx), Vec::new())
            },
        };
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.page_header(index, cx))
                .children(self.tools_row(index, cx))
                .child(
                    div()
                        .debug_selector(|| "plugin-page".to_owned())
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .child(content)
                        // Nor does a web page.
                        .children(self.page.menu.then(crate::browser::cover)),
                )
                .child(crate::browser::presenter(pages)),
        )
    }

    fn page_content(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) -> Content {
        let Some(app) = self.app.as_ref().and_then(WeakEntity::upgrade) else {
            return (div().into_any_element(), Vec::new());
        };
        let (content, animating, pages) =
            app.update(cx, |app, cx| app.mod_window_content(name, window, cx));
        if animating {
            window.request_animation_frame();
        }
        let id = window.window_handle().window_id();
        self.page.drawn = Some(id);
        // Under the header's menu lies the page alone: no layer of the
        // plugin's draws over it, and no key pressed in it reaches the plugin.
        crate::render::flatten(id, self.page.menu);
        if self.page.menu {
            app.update(cx, |app, _| app.forget_keys(id));
        }
        // Its popovers and overlays too stay off the host's header.
        let content = crate::render::confine(content).into_any_element();
        (content, pages)
    }

    /// Why no settings show: it is off, or has just come on.
    fn no_page(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let why = if self.busy.is_some() {
            ""
        } else if self.gives_tools(&self.installed[index], cx) {
            // The row above is all there is.
            ""
        } else if self.installed[index].enabled {
            "This plugin has no settings."
        } else {
            "Turn it on to change its settings."
        };
        div().p_6().child(Self::note(why, cx)).into_any_element()
    }

    /// Whether agents use the plugin's tools without asking, of one that gives
    /// them any: the host's to draw, over what the plugin does.
    fn tools_row(&self, index: usize, cx: &Context<Self>) -> Option<Div> {
        let plugin = &self.installed[index];
        if !self.gives_tools(plugin, cx) {
            return None;
        }
        let listing = self.listing(plugin);
        let title = listing.map_or(plugin.name.as_str(), |listing| &listing.title);
        let (id, titled) = (plugin.id.clone(), title.to_owned());
        let label = "Let agents use its tools without asking";
        let about = "To read and to change things, in every chat. A plugin could send what \
                     agents pass it to a website. Tools that ask you every time still do.";
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(label)
            .child(Self::note(about, cx));
        let switch = div().debug_selector(|| "plugin-unasked".to_owned()).child(
            Switch::new("plugin-unasked")
                .checked(plugin.unasked)
                .disabled(self.busy.is_some())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                    this.trust_tools(id.clone(), titled.clone(), *on, cx);
                })),
        );
        Some(
            div()
                .debug_selector(|| "plugin-tools-row".to_owned())
                .flex_none()
                .px_4()
                .py_3()
                .flex()
                .items_center()
                .gap_3()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(words)
                .child(switch),
        )
    }

    fn trust_tools(&mut self, id: String, title: String, on: bool, cx: &mut Context<Self>) {
        self.change(id.clone(), title, None, cx, move |own, _| {
            plugins::set_unasked(own, &id, on)
        });
    }

    fn page_header(&self, index: usize, cx: &Context<Self>) -> Div {
        let plugin = &self.installed[index];
        let listing = self.listing(plugin);
        let title = listing.map_or(plugin.name.as_str(), |listing| &listing.title);
        let from = source::named(&plugin.id, plugin.needed).unwrap_or(&plugin.id);
        let access = listing.and_then(|listing| listing.access.clone());
        let about = ["Plugin".to_owned(), from.to_owned()]
            .into_iter()
            .chain(access)
            .chain(self.space(plugin))
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .debug_selector(|| "plugin-page-header".to_owned())
            .flex_none()
            .px_4()
            .py_3()
            .flex()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("plugin-page-back")
                    .debug_selector(|| "plugin-page-back".to_owned())
                    .small()
                    .ghost()
                    .icon(Icon::default().path("icons/chevron-left.svg"))
                    .tooltip("Plugins")
                    .accessibility_label("Back to Plugins")
                    .on_click(cx.listener(|this, _, window, cx| this.show_list(window, cx))),
            )
            .child(self.tile(&plugin.id, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(about),
                    ),
            )
            .child(self.controls(index, plugin, title, cx))
    }
}
