//! Drawing the main window.

use {
    super::{toasts::toast, *},
    crate::render::cached::{Kept, Source},
    std::rc::Rc,
};

impl Render for MoonframeApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        tracing::trace!(target: "moonframe::interaction",
            at_us=%moonframe_core::perf::unix_micros(), renderer="gpui", stage="build_entry",
            window=window.window_handle().window_id().as_u64());
        // GPUI lays out and paints what this returns after it: the gap
        // after this span on the main thread's track is GPUI's.
        let _span = moonframe_core::span!(
            "frame.build",
            window = window.window_handle().window_id().as_u64()
        )
        .entered();
        #[cfg(all(feature = "fs", target_os = "macos"))]
        {
            self.file_surface.preview.sync(&self.workspace, window);
            self.finish_file_hover(window, cx);
            self.attachment_target(window, cx);
        }
        crate::motion::set_reduced(cx.reduce_motion());
        #[cfg(feature = "capture")]
        crate::capture::schedule(window, cx);
        #[cfg(feature = "profiler")]
        crate::frame_log::schedule(window, cx);
        moonframe_core::perf::mark("build", "gpui");
        let started = std::time::Instant::now();
        if let Some(created) = self.first_frame.take() {
            // An event-loop milestone, not proof the compositor displayed
            // pixels or that the app's first provider has answered.
            window.on_next_frame(move |_, _| {
                tracing::debug!(target: "moonframe::perf", wait = ?started.duration_since(created),
                    render_to_callback = ?started.elapsed(), "first frame callback");
            });
        }
        self.read_waiting_tabs(cx);
        let gallery_open = self.gallery.is_some_and(|gallery| {
            cx.windows()
                .iter()
                .any(|window| window.window_id() == gallery.window_id())
        });
        // Asked for and still opening, it needs them as it first draws.
        if !gallery_open && !crate::opening::any(cx) {
            self.workspace.show_demos(false);
            self.workspace.drop_catalogue();
        }
        self.cached.prepare(cx);
        // A mod's window it picked in that has closed hands it back.
        if let Some(id) = self.inspector.window
            && !cx.windows().iter().any(|window| window.window_id() == id)
        {
            self.inspector.move_to(None);
        }
        let sink = self
            .inspector
            .in_window(None)
            .then(|| self.inspector.sink())
            .flatten();
        let inspecting = sink.is_some();
        let spots = self.presence.wanted(&self.workspace, None);
        let layers = self.views.layers().clone();
        layers.begin();
        // Drawn as a cached view, everything in it is drawn again with it.
        self.cached.begin(
            window.viewport_size(),
            inspecting || !spots.is_empty() || layers.replayed(),
        );
        self.inputs.begin_frame(window.window_handle().window_id());
        self.browsers.draw_in(window.window_handle().window_id());
        let docked = self.devtools_docked();
        let last_keyed = self.motion.begin_frame();
        #[cfg(feature = "terminal")]
        self.terminals.begin_frame();
        let window_id = window.window_handle().window_id();
        crate::render::selecting_lists(window_id, base::TextSelection::has_selection(window, cx));
        if crate::render::sync_lists(&mut self.workspace, &mut self.motion, Some(window_id))
            && self.workspace.has_outgoing()
        {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.flush("list", cx)).ok();
            });
        }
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
        .layering()
        .with_keyed(&last_keyed)
        .with_cached(&mut self.cached)
        .in_window(window.window_handle().window_id());
        let body = painter.shell(cx);
        let tools = docked.then(|| painter.window(moonframe_core::DEVTOOLS, cx));
        let mut frame = painter.finish();
        self.cached.finish();
        let body = self.with_dock(body, tools, cx);
        let animating = frame.animating;
        if animating {
            window.request_animation_frame();
        }
        let live_again = std::mem::take(&mut frame.live_again);
        if !live_again.is_empty() {
            window.on_next_frame(move |_, cx| {
                for view in live_again {
                    cx.notify(view);
                }
            });
        }
        // Building the element tree from the views; GPUI lays it out and
        // paints it after. Slow frames are worth seeing in the log; fast
        // ones while animating would flood even `debug`.
        let built = started.elapsed();
        moonframe_core::perf::mark("built", "gpui");
        if built >= moonframe_core::perf::SLOW || !animating {
            moonframe_core::perf!(built, "frame: built in {built:.1?}");
        }
        // Closed windows' layers go: their ids are not reused while open.
        let open: Vec<WindowId> = cx
            .windows()
            .iter()
            .map(AnyWindowHandle::window_id)
            .collect();
        self.key_layers.retain(|id, _| open.contains(id));
        crate::render::dividers_closed(&open, window.window_handle().window_id());
        self.focus_keys.retain(|id, _| open.contains(id));
        crate::render::focus_keys_closed(&open);
        #[cfg(feature = "terminal")]
        self.terminals.windows_closed(&open);
        crate::render::list_sync_closed(&open);
        self.inputs.windows_closed(&open);
        self.after_frame(frame, window, cx);
        crate::question::in_chat::watch(window, cx);
        // A terminal that just appeared (a new tab, or one selected) takes
        // the keyboard, once it is drawn.
        #[cfg(feature = "terminal")]
        if let Some(focus) = self.terminals.end_frame() {
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        // What shells reported, then those that exited (a tab closes), once
        // drawn, each to the mod that asked.
        #[cfg(feature = "terminal")]
        let mut messages = self.terminals.take_shell_events();
        #[cfg(feature = "terminal")]
        messages.extend(self.terminals.take_exits());
        #[cfg(feature = "terminal")]
        if !messages.is_empty() {
            cx.defer_in(window, move |app, _, cx| {
                for (owner, msg) in messages {
                    app.deliver(&owner, msg, cx);
                }
            });
        }
        // The panels follow the project of the terminal last typed in.
        #[cfg(feature = "terminal")]
        if let Some(folder) = self.terminals.focused_folder(window) {
            self.project.follow(folder);
        }
        let problems = self.problems_layer(cx);
        // Both sit at the top: under a problem, which it may well mend.
        #[cfg(feature = "updates")]
        let update = self.update_pill(!problems.is_empty(), cx);
        #[cfg(not(feature = "updates"))]
        let update = None::<AnyElement>;
        let layers = if self.inspector.in_window(None) {
            self.inspector_layers(crate::render::area(window), cx)
        } else {
            self.inspector_catcher(None, cx).into_iter().collect()
        };
        let presence = self.presence_layer(window, cx);
        let toast = self.toast.as_ref().map(|(id, message)| {
            let notice = self
                .toast_notice
                .as_ref()
                .is_some_and(|(shown, ..)| shown == id);
            toast(message.clone(), notice, cx)
        });
        #[cfg(feature = "updates")]
        let toast = toast.or_else(|| self.updating.note(cx));
        let (pages, retry_browsers) = self.browsers.pages();
        self.browsers.schedule_retry(retry_browsers, window, cx);
        if self.browsers.windows_closed(&open) {
            window.request_animation_frame();
        }
        let theme = cx.theme();
        // Its keys and actions are the window's view's (`MainWindow`), which
        // the host views drawn over it are inside too.
        let root = div().id("moonframe-app");
        // GPUI translates FileDrop into a mouse move after deciding input
        // modality. After a shortcut the hitboxes would ignore both hover
        // and drop. Redispatch the first real drag move as pointer input.
        #[cfg(all(feature = "fs", target_os = "macos"))]
        let root = if self
            .workspace
            .host_value("fs")
            .and_then(|fs| fs.get("file_exchange"))
            .and_then(Data::as_str)
            == Some("browser")
        {
            root.on_drag_move::<ExternalPaths>(|event, window, cx| {
                if window.last_input_was_keyboard() {
                    let movement = event.event.clone();
                    window.defer(cx, move |window, cx| {
                        if window.last_input_was_keyboard() && cx.has_active_drag() {
                            window.dispatch_event(PlatformInput::MouseMove(movement), cx);
                        }
                    });
                }
            })
        } else {
            root
        };
        let root = root
            .size_full()
            .flex()
            .flex_col()
            // A launcher draws its own shape in a transparent window.
            .when(!crate::launcher::on(), |root| root.bg(theme.background))
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .relative()
            .capture_any_mouse_down(cx.listener(|app, event: &MouseDownEvent, window, cx| {
                app.agents_pressed(event, window, cx);
            }))
            // The shell takes what the branch bar leaves.
            .child(div().flex_1().min_h_0().child(body))
            .children(crate::branch_bar::label().map(crate::branch_bar::render))
            // Before the problems, whose details cover it.
            .children(update)
            .children(problems)
            .children(layers)
            .children(presence)
            .children(toast)
            .child(crate::browser::presenter(pages))
            .child(crate::video::sweep())
            .child(crate::machine::sweep());
        moonframe_core::perf::startup::first_view("gpui_first_view_done", || &self.workspace);
        moonframe_core::perf::startup::showing(|| &self.workspace);
        root
    }
}

impl MoonframeApp {
    /// The user pressed somewhere in `window`: agents at work there wait.
    pub(crate) fn agents_pressed(
        &mut self,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.presence.pressed(self.home(window), event.position) {
            self.user_took_over(cx);
        }
    }

    /// Learns which tab each mod offers that loads only once it shows, off
    /// the main thread and after this frame: lists of them go without their
    /// icons until then.
    fn read_waiting_tabs(&self, cx: &mut Context<Self>) {
        if !self.workspace.tabs_unread() {
            return;
        }
        cx.spawn(async move |app, cx| {
            while let Ok(Some(job)) = app.update(cx, |app, _| app.workspace.tabs_job()) {
                let read = cx.background_spawn(async move { job.run() }).await;
                let shown = app.update(cx, |app, cx| {
                    if app.workspace.show_tabs(read) {
                        app.flush("waiting tabs", cx);
                        cx.notify();
                    }
                });
                if shown.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// A kept view again, for GPUI drawing it without a frame having asked.
    pub(crate) fn redraw_kept(
        &mut self,
        source: &Source,
        size: Option<Size<Pixels>>,
        kept: &Rc<Kept>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Painter::new(
            &self.workspace,
            &mut self.motion,
            #[cfg(feature = "terminal")]
            &mut self.terminals,
            &self.inputs,
            None,
            cx.theme(),
        )
        .kept_in(window.window_handle().window_id())
        .redraw(source, size, kept, cx)
    }
}
