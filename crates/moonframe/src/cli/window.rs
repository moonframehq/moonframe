//! What the main window opens with: its frame and place, the shell, and
//! what the providers are given.

use {
    crate::{
        app::links::Started,
        launchers::Installed,
        packages,
        paths::{self, Folders},
        placement::Saved,
    },
    gpui_kit::{
        App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
        WindowOptions, component::ActiveTheme as _, point, px, size,
    },
    moonframe_core::{
        Chrome, Persist, ReadAhead, Titlebar, ViewDiagnostics, Workspace, entries::Entries,
    },
    moonframe_providers::{Discovery, ProviderOptions},
    std::{
        path::PathBuf,
        thread::{self, JoinHandle},
    },
};

/// The window's frame for what the shell asks. GPUI takes it only when it
/// opens a window, so a change to the shell's `window` waits for a restart.
///
/// A hidden title bar puts the layout under the transparent title bar with
/// the traffic lights over it on macOS, and drops the system frame on
/// Windows and Linux (client-side decorations, where the compositor allows:
/// gpui-component's `Root` then draws the resize edges and shadow). The
/// layout moves the window from its `drag = true` stacks, so AppKit must
/// not take the title bar's clicks for itself.
pub(crate) fn framed(chrome: Chrome) -> WindowOptions {
    let hidden = chrome.titlebar == Titlebar::Hidden;
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            // macOS names windows in the menu bar; taskbars and window
            // switchers elsewhere read it from each window.
            title: (!cfg!(target_os = "macos")).then(|| crate::title().into()),
            appears_transparent: hidden,
            traffic_light_position: chrome
                .traffic_lights
                .filter(|_| hidden)
                .map(|(x, y)| point(px(x), px(y))),
        }),
        window_decorations: hidden.then_some(WindowDecorations::Client),
        app_owns_titlebar_drag: hidden,
        ..Default::default()
    }
}

/// Where the main window was, read before the window opens; only with
/// the user's folder, as the rest of what the app keeps.
pub(super) fn last_place(folders: &Folders) -> Option<(PathBuf, Option<Saved>)> {
    folders
        .user
        .as_ref()
        .filter(|_| !crate::variants::running())
        .map(|_| {
            let path = crate::placement::file(folders.profile.as_deref());
            let saved = crate::placement::load(&path);
            (path, saved)
        })
}

/// What the first window loads from, read on a thread of its own while the
/// system starts the app.
pub(crate) struct Ahead {
    files: ReadAhead,
    providers: Option<Discovery>,
}

/// Starts reading; `None`, or a thread that fails, leaves it to [`load`].
pub(crate) fn read_ahead(
    entries: &Entries,
    providers: &ProviderOptions,
    folders: &Folders,
) -> Option<JoinHandle<Ahead>> {
    let (entries, folders) = (entries.clone(), folders.clone());
    let granted = providers.capabilities.clone();
    thread::Builder::new()
        .name("read-ahead".to_owned())
        // Components run here, and Luau nests as deep as on the main thread.
        .stack_size(8 << 20)
        .spawn(move || {
            let roots = entries.apply(folders.roots());
            let (files, providers) = thread::scope(|scope| {
                let find = scope.spawn(|| Discovery::of(roots.clone(), &granted));
                let files = ReadAhead::for_window(roots.clone(), crate::capabilities::compiled());
                (files, find.join().ok())
            });
            Ahead { files, providers }
        })
        .inspect_err(|error| tracing::debug!("no thread to read ahead on: {error}"))
        .ok()
}

/// Runs `open` with what `reading` read, and the launcher that `started` the
/// app: now if it is done, as it is unless the disk is slow, else once it is.
/// The main thread never waits for it, nor for the launcher's file.
pub(super) fn once_read(
    reading: Option<JoinHandle<Ahead>>,
    started: Option<(Started, Folders)>,
    cx: &mut App,
    open: impl FnOnce(Option<Ahead>, Option<(String, Installed)>, &mut App) + 'static,
) {
    let join = |reading: JoinHandle<Ahead>| reading.join().ok();
    if started.is_none() && reading.as_ref().is_none_or(JoinHandle::is_finished) {
        return open(reading.and_then(join), None, cx);
    }
    cx.spawn(async move |cx| {
        let read = cx.background_spawn(async move {
            let launcher = started.and_then(|(started, folders)| started.launcher(&folders));
            (reading.and_then(join), launcher)
        });
        let (read, launcher) = read.await;
        cx.update(|cx| open(read, launcher, cx));
    })
    .detach();
}

/// The shell and its mods, loaded for a window, and its providers if they
/// were found ahead.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load(
    ahead: Option<Ahead>,
    entries: &Entries,
    providers: &ProviderOptions,
    visible_mods_only: bool,
    diagnostics: Option<&ViewDiagnostics>,
    folders: &Folders,
    persist: Option<Box<dyn Persist>>,
    cx: &App,
) -> (Workspace, Option<Discovery>) {
    let dark = cx.theme().is_dark();
    let (mut workspace, found) = match ahead {
        Some(Ahead { files, providers }) => (
            crate::capabilities::open_for_window_read(files, dark, persist),
            providers,
        ),
        None => {
            let roots = entries.apply(folders.roots());
            let workspace = crate::capabilities::open_for_window(roots, dark, persist);
            (workspace, None)
        },
    };
    workspace.set_visible_mods_only(visible_mods_only);
    workspace.set_host("renderer", moonframe_core::Data::from("gpui"));
    if let Some(report) = &providers.on_entry_status {
        workspace.on_entry_status(report.clone());
    }
    if let Some(report) = diagnostics {
        workspace.on_view_diagnostic(report.clone());
    }
    workspace.share_views(entries.clone());
    (workspace, found)
}

/// What the app asked of providers, with where this run keeps their files.
pub(super) fn provider_options(asked: &ProviderOptions, folders: &Folders) -> ProviderOptions {
    let mut options = asked.clone();
    options.state_dir = folders
        .user
        .as_ref()
        .map(|_| paths::state(folders.profile.as_deref()).with_file_name("entry-providers"));
    // The hosts mods granted providers' `http`, kept beside them, and
    // the capabilities turned off as packages were installed.
    if folders.user.is_some() {
        options.http_grants = moonframe_providers::HttpGrants::open(
            paths::state(folders.profile.as_deref()).with_file_name("http-grants.json"),
        );
    }
    if let Some(own) = folders.own() {
        options.capability_choices = moonframe_providers::CapabilityChoices::in_folder(&own)
            .with_packages(packages::package_folders(&own));
        // Providers' `storage`, and `secrets` where there is no keyring.
        options.data_dir = Some(paths::provider_data(folders.profile.as_deref()));
    }
    options
}

/// The frame, size and place `chrome` asks for, or where the window was.
pub(crate) fn placed(chrome: Chrome, saved: Option<&Saved>, cx: &App) -> WindowOptions {
    let least = chrome.min_size.unwrap_or(moonframe_core::SMALLEST_WINDOW);
    // The shell's size if it asks, kept within the screen.
    let (width, height) = crate::variants::size_asked()
        .or(chrome.size)
        .unwrap_or((1280., 820.));
    let screen = cx.primary_display().map(|display| display.bounds().size);
    // A variant drawn hidden keeps the size it asked for.
    let (width, height) = match screen.filter(|_| !crate::variants::hidden()) {
        Some(screen) => (
            width.min(f32::from(screen.width) - 40.),
            height.min(f32::from(screen.height) - 60.),
        ),
        None => (width, height),
    };
    // A live variant's cell in the grid; else where the window last
    // was, kept on a screen; else the shell's size, centered.
    let cell = crate::variants::place(cx.primary_display().map(|display| display.visible_bounds()));
    let (window_bounds, display_id) = match cell {
        Some(cell) => (WindowBounds::Windowed(cell), None),
        None => saved
            .and_then(|saved| crate::placement::reopen(saved, least, cx))
            .map_or_else(
                || {
                    let size = size(px(width), px(height));
                    (
                        WindowBounds::Windowed(Bounds::centered(None, size, cx)),
                        None,
                    )
                },
                |(bounds, display)| (bounds, Some(display)),
            ),
    };
    // A live variant's cell, or a variant drawn hidden, can be smaller
    // than an app window may be.
    let smallest = if cell.is_some() || crate::variants::hidden() {
        (160., 100.)
    } else {
        least
    };
    WindowOptions {
        window_bounds: Some(window_bounds),
        display_id,
        window_min_size: Some(size(px(smallest.0), px(smallest.1))),
        app_id: Some(crate::app_id()),
        ..framed(chrome)
    }
}
