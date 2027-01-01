//! A mod in a window of its own (`window = "<mod>"` on a control): a tool
//! that stays open beside the main window, such as the layout picker.
//! [`MoonframeApp`] draws its content through the same painter as the main
//! window, and it draws again whenever the app changes, so what it sends
//! shows in both at once.
//!
//! A panel (`panel = true`) opens just below the pointer, over every Space
//! and full-screen app, taking the keyboard without bringing the app
//! forward (a non-activating panel on macOS), and closes once another
//! window takes the keyboard from it.

mod beside;
mod panel;

use {
    crate::{
        actions::{Dismiss, MenuKey, MenuSend},
        app::{MoonframeApp, window_state_under},
        window_bar::{self, WindowBar},
        window_flags::OnDesktop,
    },
    gpui_kit::{
        component::{ActiveTheme as _, Root},
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_core::{Display, ModWindowSize, ScreenCorner, Titlebar},
    std::rc::Rc,
};

/// The size a mod's window opens at, and its smallest, when its `window`
/// key does not say.
const SIZE: (f32, f32) = (420., 560.);
const MIN_SIZE: (f32, f32) = (280., 240.);

/// How the window of a mounted copy of a mod differs from a tool's: Escape
/// is for what it shows and does not close it, and it opens beside the main
/// window rather than over it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pane {
    /// Whether it takes the keyboard as it opens.
    pub(crate) focus: bool,
}

/// The window an app starts in, when that is not its main one.
pub(crate) struct First {
    /// The mounted copy it shows.
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) size: Option<(f32, f32)>,
    /// The app it is to the window system.
    pub(crate) app_id: String,
    pub(crate) chrome: moonframe_core::Chrome,
}

/// What a window is opened to show.
struct Shown {
    name: String,
    sizing: ModWindowSize,
    /// A mounted copy, not the mod's own.
    pane: bool,
    bar: Option<SharedString>,
}

pub(crate) struct ModWindow {
    app: Entity<MoonframeApp>,
    /// The mod it shows.
    name: String,
    titlebar: Titlebar,
    /// The bar the host draws over its layout, with this title.
    bar: Option<SharedString>,
    focus: FocusHandle,
    /// The zoom `app.window` was last told at.
    zoomed: f32,
    /// A panel, and whether it has had the keyboard: it closes as it
    /// loses it.
    panel: bool,
    keyed: bool,
    /// Escape closes it.
    dismissed: bool,
    /// Whether a `material` or the desktop shows behind its layout, so it
    /// paints no background of its own; and that material, light or dark as the app.
    material: bool,
    backdrop: Option<crate::window_material::Backdrop>,
    /// On the desktop: what lets clicks beside its layout through.
    on_desktop: Option<Rc<OnDesktop>>,
    _subscriptions: Vec<Subscription>,
}

impl ModWindow {
    /// Opens the window titled `title`, at the size the mod asks for; that
    /// of a `pane`, beside the main window, which is where it says. `then`
    /// gets the handle to raise or close it.
    pub(crate) fn open(
        app: Entity<MoonframeApp>,
        name: String,
        title: String,
        sizing: ModWindowSize,
        pane: Option<(Pane, Option<Bounds<Pixels>>)>,
        then: impl FnOnce(Option<WindowHandle<Root>>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let display = chosen(sizing.place.display, cx);
        // A panel fits the screen the pointer is on; another window, the
        // one it opens on.
        let at_pointer = sizing.place.panel.then(|| panel::pointer(cx)).flatten();
        let beside = (pane.and_then(|(_, main)| main))
            .and_then(|main| Some((main, beside::screen(main, cx)?)));
        let screen = match (&at_pointer, &beside) {
            (Some((_, screen)), _) => Some(screen.visible_bounds().size),
            (None, Some((_, screen))) => Some(screen.visible_bounds().size),
            (None, None) => display
                .clone()
                .or_else(|| cx.primary_display())
                .map(|display| display.bounds().size),
        }
        .map(|screen| (f32::from(screen.width), f32::from(screen.height)));
        let barred = is_barred(&sizing, &app, cx);
        // The bar comes on top of what the mod asked for.
        let bar = if barred {
            window_bar::HEIGHT
        } else {
            0.
        };
        let screen = screen.map(|(width, height)| (width, height - bar));
        let (mut opens, mut smallest) = fitted(sizing, screen);
        opens.1 += bar;
        smallest.1 += bar;
        let opens = size(px(opens.0), px(opens.1));
        let cornered = sizing
            .place
            .corner
            .zip(display.clone().or_else(|| cx.primary_display()));
        let display_id = display.map(|display| display.id());
        let (display_id, bounds) = match (cornered, at_pointer) {
            (Some((corner, screen)), _) => (
                Some(screen.id()),
                at_corner(screen.visible_bounds(), opens, corner),
            ),
            (None, Some((pointer, screen))) => (
                Some(screen.id()),
                panel::below(pointer, opens, screen.visible_bounds()),
            ),
            (None, None) => match beside {
                Some((main, screen)) => (
                    Some(screen.id()),
                    beside::place(main, opens, screen.visible_bounds()),
                ),
                None => (display_id, Bounds::centered(display_id, opens, cx)),
            },
        };
        let desktop = crate::window_flags::on_desktop(&sizing.place);
        let title = SharedString::from(title);
        let app_id = (app.read(cx).alone.get(&name).cloned()).unwrap_or_else(crate::app_id);
        let focus = !crate::background() && !desktop && pane.is_none_or(|(pane, _)| pane.focus);
        let options = WindowOptions {
            focus,
            display_id,
            app_id: Some(app_id),
            ..options(&sizing, title.clone(), bounds, smallest, barred)
        };
        let shown = Shown {
            name,
            sizing,
            pane: pane.is_some(),
            bar: barred.then_some(title),
        };
        crate::opening::window(
            options,
            move |window, cx| Self::root(app, shown, window, cx),
            |opened, cx| {
                let opened = opened
                    .inspect_err(|error| tracing::warn!("cannot open a mod's window: {error}"));
                then(opened.ok(), cx);
            },
            cx,
        );
    }

    /// Opens the window an app starts in when that is not its main one;
    /// `make` makes the app in it.
    pub(crate) fn open_first(
        first: First,
        make: impl FnOnce(&mut Window, &mut App) -> Entity<MoonframeApp> + 'static,
        then: impl FnOnce(Result<WindowHandle<Root>>, &mut App) + 'static,
        cx: &mut App,
    ) {
        let sizing = ModWindowSize {
            size: first.size,
            ..Default::default()
        };
        let barred = window_bar::follows(first.chrome);
        let screen = cx.primary_display().map(|display| display.bounds().size);
        let screen = screen.map(|screen| (f32::from(screen.width), f32::from(screen.height)));
        let (mut opens, mut smallest) = fitted(sizing, screen);
        if barred {
            opens.1 += window_bar::HEIGHT;
            smallest.1 += window_bar::HEIGHT;
        }
        let bounds = Bounds::centered(None, size(px(opens.0), px(opens.1)), cx);
        let title = SharedString::from(first.title);
        let options = WindowOptions {
            focus: !crate::background(),
            app_id: Some(first.app_id),
            ..options(&sizing, title.clone(), bounds, smallest, barred)
        };
        let shown = Shown {
            name: first.name,
            sizing,
            pane: true,
            bar: barred.then_some(title),
        };
        crate::opening::window(
            options,
            move |window, cx| {
                let app = make(window, cx);
                Self::root(app, shown, window, cx)
            },
            then,
            cx,
        );
    }

    /// The view of a window just opened, showing `shown` of `app`.
    fn root(
        app: Entity<MoonframeApp>,
        shown: Shown,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Root> {
        let Shown {
            name,
            sizing,
            pane,
            bar,
        } = shown;
        let place = sizing.place;
        let desktop = crate::window_flags::on_desktop(&place);
        // On the desktop it paints no background of its own either.
        let material = desktop || crate::window_material::drawn(sizing.material);
        let dark = app.read(cx).dark();
        crate::window_flags::apply(window, &place);
        let view = cx.new(|cx: &mut Context<Self>| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            let id = window.window_handle().window_id();
            let subscriptions = vec![
                cx.observe(&app, |this: &mut Self, app, cx| {
                    if let Some(backdrop) = &mut this.backdrop {
                        backdrop.set_dark(app.read(cx).dark());
                    }
                    cx.notify();
                }),
                cx.observe_window_bounds(window, |this, window, cx| {
                    if let Some(on_desktop) = &this.on_desktop {
                        on_desktop.drawn();
                    }
                    this.sync_window(window, cx);
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    this.sync_window(window, cx);
                    // A panel goes once another window takes the keyboard.
                    if this.panel {
                        if window.is_window_active() {
                            this.keyed = true;
                        } else if this.keyed {
                            window.remove_window();
                        }
                    }
                }),
                cx.on_release(move |this, cx| {
                    crate::render::unconfine(id);
                    this.app.update(cx, |app, cx| {
                        app.browsers.window_closing(id);
                        // A pane's copy is let go after its opener
                        // heard, who may show it again as it is.
                        if pane {
                            app.mod_window_gone(id, true, cx);
                            app.sync_mod_window(&this.name, None, cx);
                        } else {
                            app.sync_mod_window(&this.name, None, cx);
                            app.mod_window_gone(id, false, cx);
                        }
                    });
                }),
            ];
            let this =
                Self {
                    _subscriptions: subscriptions,
                    app,
                    name,
                    titlebar: sizing.titlebar.unwrap_or_default(),
                    bar,
                    focus,
                    zoomed: crate::zoom::scale(),
                    panel: place.panel,
                    keyed: window.is_window_active(),
                    dismissed: !pane && !desktop,
                    on_desktop: desktop.then(|| Rc::new(OnDesktop::new(window, cx))),
                    material,
                    backdrop: (sizing.material).filter(|_| material && !desktop).and_then(
                        |material| crate::window_material::Backdrop::attach(window, material, dark),
                    ),
                };
            this.sync_window(window, cx);
            this
        });
        cx.new(|cx| {
            let root = Root::new(view, window, cx);
            if material {
                root.bg(transparent_black())
            } else {
                root
            }
        })
    }

    /// Whether the bar is over the layout.
    fn shows_bar(&self, window: &Window) -> bool {
        window_bar::shown(self.bar.is_some(), window)
    }

    fn sync_window(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() && window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let modifiers = if window.is_window_active() {
            window.modifiers()
        } else {
            Modifiers::none()
        };
        let bar = if self.shows_bar(window) {
            px(window_bar::HEIGHT)
        } else {
            Pixels::ZERO
        };
        let state = window_state_under(self.titlebar, bar, window, cx);
        self.app.update(cx, |app, cx| {
            app.sync_modifiers(modifiers, cx);
            app.sync_mod_window(&self.name, Some(state), cx);
        });
    }

    fn sync_modifiers_if_changed(&self, modifiers: Modifiers, cx: &mut Context<Self>) {
        if crate::render::held_modifiers(&modifiers) != self.app.read(cx).workspace.modifiers() {
            self.app
                .update(cx, |app, cx| app.sync_modifiers(modifiers, cx));
        }
    }
}

impl Render for ModWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // At another zoom the window's size reads otherwise.
        if self.zoomed != crate::zoom::scale() {
            self.zoomed = crate::zoom::scale();
            self.sync_window(window, cx);
        }
        let name = self.name.clone();
        let (content, animating, pages) = self
            .app
            .update(cx, |app, cx| app.mod_window_content(&name, window, cx));
        if animating {
            window.request_animation_frame();
        }
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let bar = self.bar.clone().filter(|_| self.shows_bar(window));
        // Its popovers and overlays stay off the host's bar.
        let content = if self.bar.is_some() {
            crate::render::confine(content).into_any_element()
        } else {
            content
        };
        let presence = (self.app).update(cx, |app, cx| app.presence_layer(window, cx));
        let theme = cx.theme();
        div()
            .key_context("ModWindow")
            .track_focus(&self.focus)
            .on_modifiers_changed(cx.listener(|this, event: &ModifiersChangedEvent, _, cx| {
                this.app
                    .update(cx, |app, cx| app.sync_modifiers(event.modifiers, cx));
            }))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                (this.app).update(cx, |app, cx| app.agents_pressed(event, window, cx));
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
            // The shell's menu items act on this window while it is in
            // front, their messages saying it is this mod's.
            .on_action(cx.listener(|this, action: &MenuSend, window, cx| {
                let front = this.name.clone();
                this.app.update(cx, |app, cx| {
                    app.run_menu_item(&action.id, Some(&front), window, cx);
                });
            }))
            .on_action(cx.listener(|this, action: &MenuKey, window, cx| {
                let front = this.name.clone();
                let ran = this.app.update(cx, |app, cx| {
                    app.run_menu_key(&action.keystroke, Some(&front), window, cx)
                });
                if !ran {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                // Escape stops picking, or drops a selection shown here,
                // before it closes the window.
                let id = Some(window.window_handle().window_id());
                let inspecting = this.app.update(cx, |app, cx| {
                    let inspector = &app.inspector;
                    let here = inspector.picking || inspector.in_window(id);
                    if here {
                        app.dismiss(cx);
                    }
                    here
                });
                if !inspecting && this.dismissed {
                    window.remove_window();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(!self.material, |this| this.bg(theme.background))
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .children(bar.map(WindowBar::new))
            .child(div().flex_1().min_h_0().child(content))
            .children(presence)
            // Its pages, and what covers its videos, as in the main window.
            .child(crate::browser::presenter(pages))
            .child(crate::video::sweep())
            .child(crate::machine::sweep())
            .children(self.on_desktop.clone().map(|on_desktop| {
                // Painted once everything is laid out.
                canvas(|_, _, _| {}, move |_, (), _, _| on_desktop.drawn()).absolute()
            }))
    }
}

/// How a window for `sizing` opens, titled `title`.
fn options(
    sizing: &ModWindowSize,
    title: SharedString,
    bounds: Bounds<Pixels>,
    smallest: (f32, f32),
    barred: bool,
) -> WindowOptions {
    let hidden = sizing.titlebar == Some(Titlebar::Hidden);
    let desktop = crate::window_flags::on_desktop(&sizing.place);
    let options = WindowOptions {
        window_bounds: Some(if sizing.place.fullscreen {
            WindowBounds::Fullscreen(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        window_min_size: Some(size(px(smallest.0), px(smallest.1))),
        titlebar: (!desktop).then(|| TitlebarOptions {
            title: Some(title.clone()),
            appears_transparent: hidden,
            traffic_light_position: sizing
                .traffic_lights
                .filter(|_| hidden)
                .map(|(x, y)| point(px(x), px(y))),
        }),
        window_decorations: hidden.then_some(WindowDecorations::Client),
        app_owns_titlebar_drag: hidden,
        // A panel is clicked without bringing the app's other windows forward.
        kind: if sizing.place.panel || desktop {
            WindowKind::PopUp
        } else {
            WindowKind::Normal
        },
        window_background: if desktop || crate::window_material::drawn(sizing.material) {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        },
        ..Default::default()
    };
    if barred {
        window_bar::framed(title, true, options)
    } else {
        options
    }
}

/// Whether the host draws its bar over a mod's window: as the app's other
/// windows, unless the mod's `window` says who draws the title bar.
pub(crate) fn is_barred(sizing: &ModWindowSize, app: &Entity<MoonframeApp>, cx: &App) -> bool {
    !crate::window_flags::on_desktop(&sizing.place)
        && sizing.titlebar.is_none()
        && app.read(cx).bars_windows()
}

/// The screen a window asks for, if it is there: one that went away leaves
/// the choice to the system.
fn chosen(wanted: Option<Display>, cx: &App) -> Option<Rc<dyn PlatformDisplay>> {
    let primary = cx.primary_display();
    match wanted? {
        Display::Primary => primary,
        Display::External => {
            let primary_id = primary.as_ref().map(|display| display.id());
            cx.displays()
                .into_iter()
                .find(|display| Some(display.id()) != primary_id)
                .or(primary)
        },
        Display::Id(id) => cx
            .displays()
            .into_iter()
            .find(|display| crate::app::display_number(display.id()) == id),
    }
}

/// A window of `size` in the `corner` of a screen's `visible` part (without
/// the menu bar and the Dock), a little in from its edges.
fn at_corner(visible: Bounds<Pixels>, size: Size<Pixels>, corner: ScreenCorner) -> Bounds<Pixels> {
    let margin = px(crate::drop_corner::MARGIN);
    let x = if corner.left() {
        visible.origin.x + margin
    } else {
        visible.origin.x + visible.size.width - size.width - margin
    };
    let y = if corner.top() {
        visible.origin.y + margin
    } else {
        visible.origin.y + visible.size.height - size.height - margin
    };
    Bounds {
        origin: point(x, y),
        size,
    }
}

/// The size a mod's window opens at and its smallest, as `sizing` asks,
/// kept within a `screen` of that size as the main window is.
fn fitted(sizing: ModWindowSize, screen: Option<(f32, f32)>) -> ((f32, f32), (f32, f32)) {
    let (mut width, mut height) = sizing.size.unwrap_or(SIZE);
    let (mut min_width, mut min_height) = sizing.min_size.unwrap_or(MIN_SIZE);
    // An explicit minimum can outgrow the default opening size. Only the
    // screen may shrink it; an explicit size was checked against it.
    if sizing.size.is_none() {
        width = width.max(min_width);
        height = height.max(min_height);
    }
    if let Some((screen_width, screen_height)) = screen {
        width = width.min(screen_width - 40.);
        height = height.min(screen_height - 60.);
    }
    // Never smaller than its smallest, which the screen may have shrunk.
    min_width = min_width.min(width);
    min_height = min_height.min(height);
    ((width, height), (min_width, min_height))
}

#[cfg(test)]
mod tests {
    use {
        super::{MIN_SIZE, ModWindowSize, SIZE, ScreenCorner, at_corner, fitted},
        gpui_kit::{Bounds, point, px, size},
    };

    #[test]
    fn a_window_opens_in_a_corner_of_the_screens_visible_part() {
        // A screen right of the primary one, under a 25 pt menu bar.
        let visible = Bounds {
            origin: point(px(1440.), px(25.)),
            size: size(px(1920.), px(1055.)),
        };
        let window = size(px(400.), px(300.));
        let origin = |corner| at_corner(visible, window, corner).origin;
        assert_eq!(origin(ScreenCorner::TopLeft), point(px(1448.), px(33.)));
        assert_eq!(
            origin(ScreenCorner::BottomRight),
            point(px(2952.), px(772.))
        );
        assert_eq!(
            at_corner(visible, window, ScreenCorner::TopRight).size,
            window
        );
    }

    #[test]
    fn an_explicit_minimum_grows_the_default_opening_size() {
        let asked = ModWindowSize {
            size: None,
            min_size: Some((640., 480.)),
            ..Default::default()
        };
        assert_eq!(fitted(asked, None), ((640., 560.), (640., 480.)));
        assert_eq!(
            fitted(asked, Some((1920., 1080.))),
            ((640., 560.), (640., 480.))
        );
        let tall = ModWindowSize {
            size: None,
            min_size: Some((300., 700.)),
            ..Default::default()
        };
        assert_eq!(fitted(tall, None), ((420., 700.), (300., 700.)));
        // A screen smaller than the minimum still limits both sizes.
        assert_eq!(
            fitted(asked, Some((600., 500.))),
            ((560., 440.), (560., 440.))
        );
    }

    #[test]
    fn a_window_opens_at_the_mods_size_within_the_screen() {
        let unset = ModWindowSize::default();
        assert_eq!(fitted(unset, None), (SIZE, MIN_SIZE));
        let asked = ModWindowSize {
            size: Some((860., 600.)),
            min_size: Some((640., 480.)),
            ..Default::default()
        };
        assert_eq!(
            fitted(asked, Some((1920., 1080.))),
            ((860., 600.), (640., 480.))
        );
        // A small screen shrinks it, and its smallest with it.
        assert_eq!(
            fitted(asked, Some((700., 500.))),
            ((660., 440.), (640., 440.))
        );
        // The default smallest is smaller than what a mod may ask.
        let small = ModWindowSize {
            size: Some((240., 200.)),
            min_size: None,
            ..Default::default()
        };
        assert_eq!(fitted(small, None), ((240., 200.), (240., 200.)));
    }
}
