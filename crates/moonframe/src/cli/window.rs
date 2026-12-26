//! What the main window opens with: its frame and place, the shell, and
//! what the providers are given.

use {
    crate::{
        packages,
        paths::{self, Folders},
        placement::Saved,
    },
    gpui_kit::{
        App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
        component::ActiveTheme as _, point, px, size,
    },
    moonframe_core::{Chrome, Persist, Titlebar, ViewDiagnostics, Workspace, entries::Entries},
    moonframe_providers::ProviderOptions,
    std::path::PathBuf,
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

/// The shell and its mods, loaded for a window.
pub(super) fn load(
    entries: &Entries,
    providers: &ProviderOptions,
    visible_mods_only: bool,
    diagnostics: Option<&ViewDiagnostics>,
    folders: &Folders,
    persist: Option<Box<dyn Persist>>,
    cx: &App,
) -> Workspace {
    let mut workspace = crate::capabilities::open_for_window(
        entries.apply(folders.roots()),
        cx.theme().is_dark(),
        persist,
    );
    workspace.set_visible_mods_only(visible_mods_only);
    workspace.set_host("renderer", moonframe_core::Data::from("gpui"));
    if let Some(report) = &providers.on_entry_status {
        workspace.on_entry_status(report.clone());
    }
    if let Some(report) = diagnostics {
        workspace.on_view_diagnostic(report.clone());
    }
    workspace.share_views(entries.clone());
    workspace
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
        options.data_dir =
            Some(paths::state(folders.profile.as_deref()).with_file_name("provider-data"));
    }
    options
}

/// The frame, size and place `chrome` asks for, or where the window was.
pub(super) fn placed(chrome: Chrome, saved: Option<&Saved>, cx: &App) -> WindowOptions {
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
