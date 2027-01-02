//! Opening another main window.

use {super::*, moonframe_core::Persist};

/// How far another window opens from the front one.
const CASCADE: Pixels = px(28.);

/// How [`open_main_window_with`] opens a window.
#[derive(Clone, Copy, Debug, Default)]
pub struct MainWindowOptions {
    /// Its place on `display`; a little below and right of the front main
    /// window when `None`.
    pub bounds: Option<Bounds<Pixels>>,
    /// The screen `bounds` are on; the primary one when `None`.
    pub display: Option<DisplayId>,
    /// Its mods start from the state the front window's have now, or saved
    /// before they were closed, rather than from their own `init`.
    pub like_front: bool,
}

/// Opens another main window of the app, with its own copy of the
/// layout, sharing the app's providers: what File > New Window does. It
/// opens a little below and right of the front main window, and keeps no
/// state across launches (only the first window does). Does nothing
/// before the app has started. A window hidden in place of closing
/// (`stay_open`) comes back instead, as does the one closed while another
/// window stands alone (`home`).
pub fn open_main_window(cx: &mut App) {
    if crate::player::on(cx) || staying::show(cx) || home::bring_back(cx) {
        return;
    }
    open_main_window_with(MainWindowOptions::default(), |_, _, _| {}, |_, _| {}, cx);
}

/// Opens another main window as [`open_main_window`] does, placed and
/// started as `options` say: always a new one, even with one that
/// would come back.
///
/// `setup` runs in the window before it draws, with the number a view of
/// its layout ([`crate::ViewInit::window`]) and a provider's messages from
/// it (`Origin::window`) carry: where a host makes what the views show.
/// `opened` gets the window once it is open, or `None` when it could not
/// open, which is logged.
pub fn open_main_window_with(
    options: MainWindowOptions,
    setup: impl FnOnce(u64, &mut Window, &mut App) + 'static,
    opened: impl FnOnce(Option<AnyWindowHandle>, &mut App) + 'static,
    cx: &mut App,
) {
    // After any window still opening, which this one cascades from.
    crate::opening::settled(
        move |cx| {
            let Some(front) = options.like_front.then(|| front(cx)).flatten() else {
                return open_settled(options, None, setup, opened, cx);
            };
            // Both now, so that a mod that changes and closes meanwhile is not
            // handed over as it was before.
            let workspace = &front.read(cx).workspace;
            let (start, reader) = (workspace.handover(), workspace.window_state_reader());
            // Every mod's: a database may hold them.
            let saved = cx.background_spawn(async move {
                let every = Workspace::window_state_prefix("");
                reader.map(|read| read(&every)).unwrap_or_default()
            });
            crate::opening::after(
                saved,
                move |saved, cx| {
                    let start = Box::new(start.or_saved(saved));
                    open_settled(options, Some(start), setup, opened, cx);
                },
                cx,
            );
        },
        cx,
    );
}

fn open_settled(
    asked: MainWindowOptions,
    start: Option<Box<dyn Persist>>,
    setup: impl FnOnce(u64, &mut Window, &mut App) + 'static,
    opened: impl FnOnce(Option<AnyWindowHandle>, &mut App) + 'static,
    cx: &mut App,
) {
    let Some(hub) = hub_of(cx) else {
        tracing::warn!("no window opened: the app has not started");
        opened(None, cx);
        return;
    };
    let launch = hub.read(cx).launch.clone();
    let mut workspace = crate::capabilities::open_for_window(
        launch.entries.apply(launch.folders.roots()),
        cx.theme().is_dark(),
        start,
    );
    workspace.set_visible_mods_only(hub.read(cx).visible_mods_only);
    if let Some(report) = &launch.providers.on_entry_status {
        workspace.on_entry_status(report.clone());
    }
    if let Some(report) = &launch.view_diagnostics {
        workspace.on_view_diagnostic(report.clone());
    }
    workspace.share_views(launch.entries.clone());
    let bounds = asked.bounds.unwrap_or_else(|| cascaded(launch.chrome, cx));
    let least = launch
        .chrome
        .min_size
        .unwrap_or(moonframe_core::SMALLEST_WINDOW);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: asked.bounds.and(asked.display),
        window_min_size: Some(size(px(least.0), px(least.1))),
        app_id: Some(crate::app_id()),
        ..crate::cli::framed(launch.chrome)
    };
    crate::opening::window(
        options,
        move |window, cx| {
            let app = cx.new(|cx| {
                MoonframeApp::new(
                    workspace,
                    launch.chrome,
                    launch.folders,
                    launch.backends,
                    launch.views,
                    window,
                    cx,
                )
            });
            setup(app.read(cx).id, window, cx);
            // It cascades rather than reopening where it was: only the first
            // window's place is kept.
            let view = cx.new(|cx| MainWindow::new(app, None, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        },
        |window, cx| match window {
            Ok(window) => {
                cx.activate(true);
                opened(Some(window.into()), cx);
            },
            Err(error) => {
                tracing::warn!("cannot open another window: {error}");
                opened(None, cx);
            },
        },
        cx,
    );
}

/// Where another window opens: below and right of the front main window,
/// back at its screen's corner when that would leave the screen; at the
/// shell's size, centered, when there is none. As large as that window, or
/// at the shell's size when windows are to open at it (`remember`).
fn cascaded(chrome: Chrome, cx: &mut App) -> Bounds<Pixels> {
    let front = front(cx).map(|app| app.read(cx).main_window);
    let placed = front
        .and_then(|id| {
            cx.windows()
                .into_iter()
                .find(|window| window.window_id() == id)
        })
        .and_then(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    (
                        window.bounds(),
                        window.display(cx).map(|display| display.bounds()),
                    )
                })
                .ok()
        });
    let Some((bounds, screen)) = placed else {
        let (width, height) = chrome.size.unwrap_or((1280., 820.));
        return Bounds::centered(None, size(px(width), px(height)), cx);
    };
    let opens = match chrome.new_window_size() {
        Some((width, height)) => size(px(width), px(height)),
        None => bounds.size,
    };
    let mut origin = bounds.origin + point(CASCADE, CASCADE);
    if let Some(screen) = screen
        && (origin.x + opens.width > screen.right() || origin.y + opens.height > screen.bottom())
    {
        origin = screen.origin + point(CASCADE, CASCADE);
    }
    Bounds::new(origin, opens)
}
