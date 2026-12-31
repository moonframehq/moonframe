//! The component browser's own window, so browsing never blocks the main
//! one. [`MoonframeApp`] draws its content (the previews go through the same
//! painter as the main window), and it draws again whenever the app changes:
//! a reload, a new choice, a theme switch.

use {
    crate::{
        actions::{Dismiss, ShowComponent},
        app::MoonframeApp,
        window_bar::{self, WindowBar},
    },
    gpui_kit::{
        component::{
            ActiveTheme as _, Icon, Root,
            input::{Input, InputEvent, InputState},
        },
        prelude::FluentBuilder as _,
        *,
    },
};

const WIDTH: f32 = 900.;
const HEIGHT: f32 = 620.;

pub(crate) struct Gallery {
    app: Entity<MoonframeApp>,
    focus: FocusHandle,
    /// The filter over the list.
    search: Entity<InputState>,
    _changes: Subscription,
    _search: Subscription,
}

impl Gallery {
    /// Opens the window; `then` gets the handle to raise or close it.
    pub(crate) fn open(
        app: Entity<MoonframeApp>,
        then: impl FnOnce(Option<WindowHandle<Root>>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let options = WindowOptions {
            focus: !crate::background(),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(560.), px(360.))),
            app_id: Some(crate::app_id()),
            ..Default::default()
        };
        let options = window_bar::framed("Components", app.read(cx).bars_windows(), options);
        crate::opening::window(
            options,
            |window, cx| {
                let view = cx.new(|cx| Self::new(app, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            },
            |opened, cx| {
                let opened = opened.inspect_err(|error| {
                    tracing::warn!("cannot open the components window: {error}")
                });
                then(opened.ok(), cx);
            },
            cx,
        );
    }

    fn new(app: Entity<MoonframeApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let id = window.window_handle().window_id();
        cx.on_release(move |_, _| crate::render::unconfine(id))
            .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search components"));
        search.update(cx, |search, cx| search.focus(window, cx));
        let search_changes = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            _changes: cx.observe(&app, |_, _, cx| cx.notify()),
            _search: search_changes,
            app,
            focus,
            search,
        }
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().to_string();
        let theme = cx.theme();
        let search = Input::new(&self.search)
            .cleanable(true)
            .focus_bordered(false)
            .prefix(
                Icon::default()
                    .path("icons/search.svg")
                    .text_color(theme.muted_foreground),
            )
            .h(px(36.))
            .px_3()
            .rounded(px(10.))
            .bg(theme.background)
            .shadow_xs()
            .into_any_element();
        let (content, animating) = self.app.update(cx, |app, cx| {
            app.gallery_content(&query, search, window, cx)
        });
        if animating {
            window.request_animation_frame();
        }
        let barred = self.app.read(cx).bars_windows();
        // The previews' popovers and overlays stay off the host's bar.
        let content = if barred {
            crate::render::confine(content).into_any_element()
        } else {
            content
        };
        let barred = window_bar::shown(barred, window);
        let theme = cx.theme();
        div()
            .key_context("Gallery")
            .track_focus(&self.focus)
            .on_action(|_: &Dismiss, window, _| window.remove_window())
            .on_action(cx.listener(|this, action: &ShowComponent, _, cx| {
                this.app
                    .update(cx, |app, cx| app.show_component(&action.name, cx));
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .child(crate::render::hold::watch())
            .when(barred, |this| this.child(WindowBar::new("Components")))
            .child(div().flex_1().min_h_0().child(content))
    }
}
