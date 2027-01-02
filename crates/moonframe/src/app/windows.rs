//! The windows besides the main one: the components browser and mods'
//! own, and what each frame leaves to do.

use super::*;

/// Runs `f` after the current update, and after every window already asked
/// for has opened, so it finds their handles.
pub(super) fn after_opening(cx: &mut App, f: impl FnOnce(&mut App) + 'static) {
    cx.defer(move |cx| crate::opening::settled(f, cx));
}

/// Whether the window of `handle` has not closed.
pub(super) fn is_open(handle: WindowHandle<component::Root>, cx: &App) -> bool {
    cx.windows()
        .iter()
        .any(|window| window.window_id() == handle.window_id())
}

impl MoonframeApp {
    /// Publishes a mod window's state, or forgets it when the window closes.
    pub(crate) fn sync_mod_window(
        &mut self,
        name: &str,
        state: Option<WindowState>,
        cx: &mut Context<Self>,
    ) {
        let closed = state.is_none();
        self.workspace.set_mod_window(name, state);
        self.flush("window", cx);
        if closed && name == moonframe_core::DEVTOOLS {
            self.devtools_window_closed(cx);
        }
        if closed {
            self.alone.remove(name);
            #[cfg(feature = "desktop")]
            if let Some(session) = &mut self.desktop {
                session.unmount_owner(name);
            }
            self.scratch_closed(name, cx);
        }
    }

    /// Whether the window `id` is this app's: its main window, a mod's it
    /// opened, its components browser or theme picker, or one it drew in.
    pub(crate) fn owns(&self, id: WindowId) -> bool {
        id == self.main_window
            || self.key_layers.contains_key(&id)
            || (self.mod_windows.values())
                .chain(&self.gallery)
                .chain(&self.themes)
                .any(|handle| handle.window_id() == id)
    }

    /// What agents' calls reach the windows by, for a test to call as one.
    #[cfg(all(test, unix, feature = "markdown", feature = "connections"))]
    pub(crate) fn windows_for_tests(&self, cx: &App) -> Windows {
        self.hub.read(cx).windows()
    }

    /// The miniapps outside the app's layers, for a test to add one.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn entries_for_tests(&self, cx: &App) -> moonframe_core::entries::Entries {
        self.hub.read(cx).entries().clone()
    }

    /// The window open on the mod `name`, if any.
    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn mod_window_handle(&self, name: &str) -> Option<WindowHandle<component::Root>> {
        self.mod_windows.get(name).copied()
    }

    /// The main window, the one this app draws.
    #[cfg(any(feature = "connections", all(test, unix, feature = "markdown")))]
    pub(crate) fn main_window_id(&self) -> WindowId {
        self.main_window
    }

    /// `window` as [`crate::presence`] tells the app's windows apart.
    pub(crate) fn home(&self, window: &Window) -> crate::presence::Home {
        (!self.is_main(window)).then(|| window.window_handle().window_id())
    }

    /// The window other than the main one that draws the mod `name`, if any
    /// does: one of its own, or that of the mod it is in, or Settings.
    pub(crate) fn home_of(&self, name: &str, cx: &App) -> crate::presence::Home {
        let root = self.workspace.window_showing(name)?;
        let open = |id: &WindowId| cx.windows().iter().any(|window| window.window_id() == *id);
        let own = self.mod_windows.get(&root).map(|own| own.window_id());
        own.filter(open).or_else(|| self.settings_open(cx))
    }

    /// Whether this app's mods draw in the window `id`.
    pub(crate) fn draws_in(&self, id: WindowId, cx: &App) -> bool {
        id == self.main_window
            || (self.mod_windows.values()).any(|window| window.window_id() == id)
            || self.settings_open(cx) == Some(id)
    }

    /// Whether `window` is the main window, not a mod's, the components
    /// browser or the theme picker. None is while the app is away from it.
    pub(crate) fn is_main(&self, window: &Window) -> bool {
        self.home == home::Home::Main && window.window_handle().window_id() == self.main_window
    }

    /// Shows the component `name` (or the last one, when empty) in the
    /// browser's window, opening it if it is closed.
    pub(crate) fn show_component(&mut self, name: &str, cx: &mut Context<Self>) {
        if !cfg!(feature = "studio") {
            return;
        }
        if !name.is_empty() {
            self.chosen = name.to_owned();
        }
        // The demos run only while their window is open.
        self.load_gallery(cx);
        // Both after this update: the action may have come from the
        // browser's own window, which cannot be updated while it is busy,
        // and a new window draws by asking the app. Look up the handle then
        // too: an earlier request may still be opening it.
        let app = cx.entity();
        after_opening(cx, move |cx| {
            let open = app.read(cx).gallery.filter(|gallery| is_open(*gallery, cx));
            match open {
                Some(_) if crate::background() => {},
                Some(gallery) => {
                    let _ = gallery.update(cx, |_, window, _| window.activate_window());
                },
                None => Gallery::open(
                    app.clone(),
                    move |gallery, cx| app.update(cx, |app, _| app.gallery = gallery),
                    cx,
                ),
            }
        });
    }

    /// Opens the mod `name` in a window of its own, or raises it; `place`
    /// outranks where the mod's `window` key puts it, `size` the size it
    /// opens at, and `title` its own title. An open window grows to
    /// `size`, never shrinks.
    pub(super) fn show_mod_window(
        &mut self,
        name: &str,
        place: Option<moonframe_core::WindowPlace>,
        size: Option<(f32, f32)>,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.show_window(name, place, size, title, None, cx);
    }

    /// The same, for a mod or, with `pane`, a mounted copy of one.
    pub(super) fn show_window(
        &mut self,
        name: &str,
        place: Option<moonframe_core::WindowPlace>,
        size: Option<(f32, f32)>,
        title: Option<String>,
        pane: Option<crate::mod_window::Pane>,
        cx: &mut Context<Self>,
    ) {
        let Some(slot) = self.workspace.prepare_mod_window(name) else {
            tracing::warn!("no mod `{name}` to open in a window");
            return;
        };
        let title = title
            .or_else(|| slot.meta().and_then(|meta| meta.title.clone()))
            .unwrap_or_else(|| name.to_owned());
        // A mod's `window` key is about its own, not a copy's.
        let own = slot.meta().filter(|_| pane.is_none());
        let mut sizing = own.and_then(|meta| meta.window).unwrap_or_default();
        if let Some(place) = place {
            sizing.place = place;
        }
        if let Some(size) = size {
            sizing.size = Some(size);
            // Never under its smallest, which would refuse to open.
            sizing.min_size = sizing
                .min_size
                .map(|min| (min.0.min(size.0), min.1.min(size.1)));
        }
        // A corner is the app's own placing (`app:corner`), and a panel
        // goes where the pointer is: neither is a mod's choice of screen. One
        // on the desktop has a corner too, of the screen the mod chooses.
        if (sizing.place.corner.is_none() || sizing.place.desktop)
            && (sizing.place.display.is_some() || sizing.place.fullscreen)
            && !self.built_with(name, cfg!(feature = "displays"), "displays")
        {
            sizing.place = moonframe_core::WindowPlace {
                corner: sizing.place.corner,
                panel: sizing.place.panel,
                desktop: sizing.place.desktop,
                on_top: sizing.place.on_top,
                private: sizing.place.private,
                ..moonframe_core::WindowPlace::default()
            };
        }
        // After this update, as for the components window: the click may
        // have come from that window, which is busy until it returns.
        // Look up the handle then too: an earlier request in this batch
        // may be opening or closing the same mod's window.
        let app = cx.entity();
        let name = name.to_owned();
        let main = self.main_window;
        after_opening(cx, move |cx| {
            let open = (app.read(cx).mod_windows)
                .get(&name)
                .copied()
                .filter(|handle| is_open(*handle, cx));
            match open {
                Some(_) if crate::background() => {},
                // On the desktop it is there already, under what the user
                // works in, whatever this request says of its place.
                Some(handle) if crate::render::solid::is_noted(handle.window_id()) => {
                    let Some(size) = size else {
                        return;
                    };
                    let _ = handle.update(cx, |_, window, cx| {
                        crate::window_flags::grow_on_desktop(window, size, cx);
                    });
                },
                Some(handle) => {
                    // One that leaves the keyboard where it is still comes
                    // forward: the window that had it then comes back over.
                    let keeps = pane
                        .filter(|pane| !pane.focus)
                        .and_then(|_| cx.active_window())
                        .filter(|active| active.window_id() != handle.window_id());
                    // It opened as any window, though asked for on the
                    // desktop now.
                    sizing.place.desktop = false;
                    let barred = crate::mod_window::is_barred(&sizing, &app, cx);
                    let _ = handle.update(cx, |_, window, _| {
                        if let Some((width, mut height)) = size {
                            if barred {
                                height += crate::window_bar::HEIGHT;
                            }
                            let size = (width, height);
                            grow(window, size);
                        }
                        window.activate_window();
                    });
                    if let Some(active) = keeps {
                        let _ = active.update(cx, |_, window, _| window.activate_window());
                    }
                },
                None => {
                    let opened = app.clone();
                    let opens = name.clone();
                    // Beside the main window, where it will be.
                    let pane = pane.map(|pane| (pane, growth::settles_at(main, cx)));
                    ModWindow::open(
                        app,
                        opens,
                        title,
                        sizing,
                        pane,
                        move |handle, cx| {
                            opened.update(cx, |app, cx| match handle {
                                Some(handle) => {
                                    app.mod_windows.insert(name, handle);
                                },
                                None => {
                                    app.workspace.set_mod_window(&name, None);
                                    app.scratch_closed(&name, cx);
                                },
                            });
                        },
                        cx,
                    );
                },
            }
        });
    }

    /// Does what the mod `from` asked with `app:window`: opens a mod's
    /// window (what it was sent is already delivered) or closes it. A
    /// preview asks nothing.
    pub(super) fn window_request(
        &mut self,
        from: &str,
        request: WindowRequest,
        cx: &mut Context<Self>,
    ) {
        if from.starts_with(moonframe_core::DEMO) {
            return;
        }
        // A panel lies over every app and takes the keyboard without the
        // app coming forward; a window on top lies over every app, and a
        // private one hides from screen shares: only the app's own mods
        // may open one, never a package's, an embedder's entry or a
        // scratch window.
        let place = match &request {
            WindowRequest::Open { place, .. } => *place,
            WindowRequest::Scratch(request) => request.place,
            WindowRequest::Pane(_) | WindowRequest::Close(_) | WindowRequest::ClosePane(_) => None,
        };
        if place.is_some_and(|place| place.special())
            && (matches!(request, WindowRequest::Scratch(_)) || !self.workspace.own_module(from))
        {
            let what = match place {
                Some(place) if place.panel => "panels",
                Some(place) if place.desktop => "windows on the desktop",
                _ => "windows on top or private",
            };
            self.workspace.refuse(
                from,
                Error::new(format!("`app:window`: only the app's own mods open {what}")),
            );
            return;
        }
        match request {
            #[cfg(feature = "connections")]
            WindowRequest::Open { name, .. } if name == moonframe_core::SETTINGS_CONNECTIONS => {
                self.show_settings(crate::settings_window::Page::Connections, cx);
            },
            WindowRequest::Open { name, .. } if self.workspace.slot(&name).is_none() => {
                self.workspace.refuse(
                    from,
                    Error::new(format!("`app:window`: no mod named `{name}`")),
                );
            },
            WindowRequest::Open {
                name,
                place,
                size,
                closed,
                ..
            } => {
                if closed.is_none() && self.open_settings_in_host(&name, cx) {
                    return;
                }
                // A page of Settings opens there, in a build that has them.
                #[cfg(feature = "connections")]
                if closed.is_none()
                    && let Some(page) = self.settings_page(&name)
                {
                    self.show_settings(page, cx);
                    return;
                }
                self.show_mod_window(&name, place, size, None, cx);
                if let Some(msg) = closed {
                    self.tell_on_close(from, &name, msg, cx);
                }
            },
            WindowRequest::Scratch(request) => self.scratch_window(from, request, cx),
            WindowRequest::Pane(pane) => {
                let name = pane.instance.key(from);
                let shown = crate::mod_window::Pane { focus: pane.focus };
                self.show_window(&name, None, pane.size, pane.title, Some(shown), cx);
                if let Some(msg) = pane.closed {
                    self.tell_on_close(from, &name, msg, cx);
                }
            },
            WindowRequest::ClosePane(instance) => {
                self.window_request(from, WindowRequest::Close(instance.key(from)), cx);
            },
            WindowRequest::Close(name) => {
                // After this update: the mod may have asked from its own
                // window, which is busy until it returns. Resolve its
                // handle after any earlier deferred open has run. A scratch
                // window may belong to another main window, so route to its
                // owner through the hub.
                let target = if moonframe_core::entries::is_scratch(&name) {
                    self.hub
                        .read(cx)
                        .scratch_owner_by_name(&name)
                        .unwrap_or_else(|| cx.entity())
                } else {
                    cx.entity()
                };
                after_opening(cx, move |cx| {
                    let handle = target.update(cx, |app, _| app.mod_windows.remove(&name));
                    if let Some(handle) = handle {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                });
            },
        }
    }

    /// A mod window's content, whether it is still moving, and its pages.
    pub(crate) fn mod_window_content(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool, Vec<Rc<crate::browser::Page>>) {
        let id = Some(window.window_handle().window_id());
        crate::render::selecting_lists(
            window.window_handle().window_id(),
            base::TextSelection::has_selection(window, cx),
        );
        if crate::render::sync_lists(&mut self.workspace, &mut self.motion, id)
            && self.workspace.has_outgoing()
        {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.flush("list", cx)).ok();
            });
        }
        // Inspect Element picks here too, once the pointer comes here.
        let inspected = self.inspector.in_window(id);
        let sink = inspected.then(|| self.inspector.sink()).flatten();
        self.inputs.begin_frame(window.window_handle().window_id());
        self.browsers.draw_in(window.window_handle().window_id());
        // What this window draws now replaces what it drew last.
        #[cfg(feature = "terminal")]
        self.terminals
            .begin_window_frame(window.window_handle().window_id());
        let spots = self.presence.wanted(&self.workspace, id);
        let mut painter = Painter::new(
            &self.workspace,
            &mut self.motion,
            #[cfg(feature = "terminal")]
            &mut self.terminals,
            &self.inputs,
            sink,
            cx.theme(),
        )
        .with_browsers(&mut self.browsers)
        .with_views(&mut self.views)
        .with_spots(spots)
        .in_window(window.window_handle().window_id());
        let content = painter.window(name, cx);
        let frame = painter.finish();
        let catches = frame.catches;
        let (pages, retry) = self.browsers.pages();
        self.browsers.schedule_retry(retry, window, cx);
        #[cfg(feature = "terminal")]
        self.terminals.end_window_frame();
        let animating = self.after_frame(frame, window, cx);
        let inspector = if inspected {
            self.inspector_layers(crate::render::area(window), cx)
        } else {
            self.inspector_catcher(id, cx).into_iter().collect()
        };
        let problems = self.problems_layer(cx);
        // On the desktop, clicks beside what a mod draws are the desktop's,
        // but not while a menu waits for one or the host draws over it.
        if catches || inspected || !problems.is_empty() || self.presence.is_in(id) {
            crate::render::solid::fill(window);
        }
        let content = div()
            .relative()
            .size_full()
            .child(content)
            .children(problems)
            .children(inspector)
            .into_any_element();
        (content, animating, pages)
    }

    /// Forgets what a mod drew in the window `id`, which the host now uses
    /// for something of its own: its keys, which it would go on hearing, and
    /// its web pages, which would stay over what the host draws.
    pub(crate) fn mod_left_window(&mut self, id: WindowId) {
        self.forget_keys(id);
        self.browsers.leave_window(id);
        #[cfg(feature = "terminal")]
        self.terminals.leave_window(id);
        crate::render::unconfine(id);
    }

    /// The host's window `id`, where mods drew, is closing: takes what they
    /// drew out of it while it is still there.
    pub(crate) fn host_window_closing(&mut self, id: WindowId) {
        self.mod_left_window(id);
        self.browsers.window_closing(id);
    }

    /// Forgets the keys the mod in the window `id` wants, until it is drawn
    /// there again.
    pub(crate) fn forget_keys(&mut self, id: WindowId) {
        self.key_layers.remove(&id);
        self.focus_keys.remove(&id);
    }

    /// Does what a frame drawn in `window` left to do: keeps the keys of
    /// its open popovers and overlays, asks for the rows its lists want,
    /// and makes its views. Returns whether it still moves.
    pub(super) fn after_frame(
        &mut self,
        frame: Finished,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.key_layers
            .insert(window.window_handle().window_id(), frame.key_layers);
        let id = window.window_handle().window_id();
        crate::render::dividers_drawn(id);
        crate::render::focus_keys_drawn(id);
        self.focus_keys.insert(id, frame.focus_keys);
        self.request_list_rows(frame.list_requests, cx);
        self.make_views(window, cx);
        self.workspace.luau_after_frame();
        frame.animating
    }

    /// Has each mod build the list rows the frame just drawn showed without,
    /// once the frame is done, and draws again if any changed.
    fn request_list_rows(&self, requests: Vec<crate::render::ListRequest>, cx: &mut Context<Self>) {
        if requests.is_empty() {
            return;
        }
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                let mut changed = false;
                for (owner, id, window) in &requests {
                    changed |= this.workspace.set_list_window(owner, id, *window);
                }
                if changed {
                    this.flush("list", cx);
                }
            })
            .ok();
        });
    }

    /// Makes the views the frame drew that are not made yet, and gives the
    /// others their new props, once the frame is done; draws again to show
    /// what was made.
    fn make_views(&mut self, window: &Window, cx: &mut Context<Self>) {
        let requests = self.views.take_requests();
        if requests.is_empty() {
            return;
        }
        // In the window that drew them, which a view may want at its start.
        let this = cx.entity().downgrade();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.views.apply(requests, window, cx) {
                    cx.notify();
                }
            });
        });
    }

    /// The browser window's content, and whether it is still moving.
    pub(crate) fn gallery_content(
        &mut self,
        query: &str,
        search: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        crate::render::sync_lists(&mut self.workspace, &mut self.motion, None);
        self.inputs.begin_frame(window.window_handle().window_id());
        let mut painter = Painter::new(
            &self.workspace,
            &mut self.motion,
            #[cfg(feature = "terminal")]
            &mut self.terminals,
            &self.inputs,
            None,
            cx.theme(),
        )
        .previewing();
        let content = painter.gallery(&self.chosen, query, search, cx);
        let frame = painter.finish();
        self.request_list_rows(frame.list_requests, cx);
        let loading = self.workspace.catalogue_progress().is_some();
        (content, frame.animating || loading)
    }

    /// Asks an agent to add the component `name`, at the selection if any.
    pub(crate) fn copy_component_request(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(component) = self
            .workspace
            .components()
            .iter()
            .find(|component| component.name == name)
        else {
            return;
        };
        let place = match &self.inspector.selected {
            Some(selected) => format!(
                "at the selected element:\n\n{}",
                inspect::report(selected, &self.workspace)
            ),
            None => "where it fits (no element is selected; use Developer > Inspect Element to pick a place).".to_owned(),
        };
        let request = format!(
            "Add the `{name}` component ({}) {place}\nIt is used like this:\n\n{}\n",
            component.path.display(),
            component.usage
        );
        self.copy(request, cx);
    }
}

/// Makes `window` at least `size`, keeping what the user made larger.
fn grow(window: &mut Window, size: (f32, f32)) {
    let now = window.viewport_size();
    let width = f32::from(now.width).max(size.0);
    let height = f32::from(now.height).max(size.1);
    if width > f32::from(now.width) || height > f32::from(now.height) {
        window.resize(gpui_kit::size(px(width), px(height)));
    }
}
