//! The main window's view: the app, and the host views drawn over it (see
//! `crate::hosted::layers`).
//!
//! GPUI draws again every view a notified view was drawn inside. The app is
//! drawn here as a cached view, beside the host views rather than around
//! them, so a host view drawing again by itself draws this view and GPUI's
//! root, and the app is replayed as it was painted. Anything else the app
//! does that needs drawing notifies it, which draws this view too.
//!
//! The window's keys and actions are here, around both, so that a key typed
//! in a host view reaches them as it did when the view was inside the app.

use {
    crate::{app::*, launch::InitialCapture},
    moonframe_providers::window_agent::WindowAgent,
};

/// The app, and the host views it shows.
pub(crate) struct MainWindow {
    app: Entity<MoonframeApp>,
    /// Dropping this window cancels the listener and drops its private capture.
    agent: Option<(WindowAgent, Task<()>)>,
    /// Keep the window's place for the next launch, while it is open.
    _placement: Option<[Subscription; 2]>,
    /// The zoom `app.window` was last told at.
    zoomed: f32,
}

impl MainWindow {
    /// The window showing `app`, saving its place to `placement` as it
    /// changes when that is given.
    pub(crate) fn new(
        app: Entity<MoonframeApp>,
        placement: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        moonframe_core::perf::startup::mark("gpui_window_open");
        // A pop-out may keep this workspace alive after the main window closes.
        crate::input::accessibility::install_focus_forwarder();
        let id = window.window_handle().window_id();
        cx.on_release(move |main, cx| {
            main.app.update(cx, |app, cx| {
                app.cancel_source_files();
                app.browsers.window_closing(id);
                app.close_panes(cx);
            });
        })
        .detach();
        Self {
            app,
            agent: None,
            _placement: placement.map(|path| crate::placement::remember(path, window, cx)),
            zoomed: crate::zoom::scale(),
        }
    }

    pub(crate) fn install_capture(&mut self, capture: InitialCapture, cx: &mut Context<Self>) {
        match capture {
            InitialCapture::Picker(picker) => {
                self.with_app(cx, |app, _| app.workspace.arm_capture(picker));
            },
            InitialCapture::Agent(mut agent) => {
                let (sender, mut wakes) = futures::channel::mpsc::unbounded();
                let wake = Arc::new(move || {
                    let _ = sender.unbounded_send(());
                });
                self.with_app(cx, |app, _| {
                    app.inspector.capture_main_only = true;
                    agent.install(&mut app.workspace, wake);
                });
                let listener = cx.spawn(async move |main, cx| {
                    while wakes.next().await.is_some() {
                        if main.update(cx, Self::drain_agent).is_err() {
                            break;
                        }
                    }
                });
                self.agent = Some((agent, listener));
                // A mod window can keep the workspace alive after this window.
                cx.on_release(|main, cx| {
                    if let Some((agent, _)) = main.agent.take() {
                        main.app.update(cx, |app, cx| {
                            if agent.close(&mut app.workspace) {
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            },
        }
    }

    fn drain_agent(&mut self, cx: &mut Context<Self>) {
        let Some((agent, _)) = &mut self.agent else {
            return;
        };
        self.app.update(cx, |app, cx| {
            if agent.drain_live(&mut app.workspace) {
                cx.notify();
            }
        });
    }

    /// Runs `f` on the app, from one of the window's actions.
    fn with_app(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut MoonframeApp, &mut Context<MoonframeApp>),
    ) {
        self.app.update(cx, f);
    }

    /// Re-syncs `app.modifiers` only when pointer events disagree with what the
    /// workspace remembers, costing a single comparison in the steady state.
    fn sync_modifiers_if_changed(&self, modifiers: Modifiers, cx: &mut Context<Self>) {
        if crate::render::held_modifiers(&modifiers) != self.app.read(cx).workspace.modifiers() {
            self.with_app(cx, |app, cx| app.sync_modifiers(modifiers, cx));
        }
    }
}

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static FIRST_VIEW: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        moonframe_core::perf::startup::mark_once(&FIRST_VIEW, "gpui_first_view");
        // At another zoom the window's size reads otherwise.
        if self.zoomed != crate::zoom::scale() {
            self.zoomed = crate::zoom::scale();
            self.app.update(cx, |app, cx| app.sync_window(window, cx));
        }
        let app = self.app.read(cx);
        let layers = app.views.layers().clone();
        let focus = app.focus.clone();
        // While inspecting, every node notes where it lands in each frame.
        let replayed = layers.replayable() && !app.inspector.in_window(None);
        layers.set_replayed(replayed);
        // Clicking non-focusable chrome (buttons, tabs, headers, dividers)
        // blurs the window to `None`; restoring the window's own focus handle
        // keeps `on_modifiers_changed` and window actions on the dispatch path.
        if window.focused(cx).is_none() {
            focus.focus(window, cx);
        }
        let view = AnyView::from(self.app.clone());
        let content = if replayed {
            let mut style = StyleRefinement::default();
            style.size.width = Some(relative(1.).into());
            style.size.height = Some(relative(1.).into());
            view.cached(style).into_any_element()
        } else {
            view.into_any_element()
        };
        #[cfg(all(feature = "replay", target_os = "macos"))]
        let heard = crate::replay::listener(window);
        let window = div().id("moonframe-window");
        #[cfg(all(feature = "replay", target_os = "macos"))]
        let window = window.children(heard);
        window
            .key_context(match (crate::release(), crate::variants::live()) {
                (true, false) => "MoonframeApp",
                (false, false) => "MoonframeApp developer",
                (true, true) => "MoonframeApp variant",
                (false, true) => "MoonframeApp developer variant",
            })
            .track_focus(&focus)
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.with_app(cx, |app, cx| app.sync_modifiers(event.modifiers, cx));
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.sync_modifiers_if_changed(event.modifiers, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.sync_modifiers_if_changed(event.modifiers, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.sync_modifiers_if_changed(event.modifiers, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleTheme, window, cx| {
                this.with_app(cx, |app, cx| {
                    app.run(SHELL, Command::ToggleTheme, window, cx)
                });
            }))
            .on_action(cx.listener(|this, _: &Inspect, _, cx| {
                this.with_app(cx, |app, cx| app.toggle_inspect(cx));
            }))
            .on_action(cx.listener(|this, action: &QuickInspect, _, cx| {
                this.with_app(cx, |app, cx| {
                    if !app.quick_inspect_key(&action.keystroke, cx) {
                        cx.propagate();
                    }
                });
            }))
            .on_action(cx.listener(|this, action: &MenuSend, window, cx| {
                this.with_app(cx, |app, cx| {
                    app.run_menu_item(&action.id, None, window, cx)
                });
            }))
            .on_action(cx.listener(|this, action: &MenuKey, window, cx| {
                this.with_app(cx, |app, cx| {
                    if !app.run_menu_key(&action.keystroke, None, window, cx) {
                        cx.propagate();
                    }
                });
            }))
            .on_action(
                cx.listener(|this, action: &crate::variants::VariantZoom, window, cx| {
                    this.with_app(cx, |app, cx| app.variant_zoom(action.step, window, cx));
                }),
            )
            .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
                this.with_app(cx, |app, cx| app.dismiss(cx));
            }))
            .relative()
            .size_full()
            .child(content)
            .child(layers.element())
    }
}
