//! App-wide menu actions routed through the hub to the front main window,
//! or to every main window when an action changes them all.

use super::{super::*, on_every, on_front, open_main_window};

/// Registers the menu actions that need no particular window, handled
/// app-wide, so they work from the menu bar or their shortcut whichever
/// window has focus, or none (the app in the background, or every window
/// minimized): in the front main window, or in every one for what changes
/// them all.
pub(super) fn register(cx: &mut App) {
    cx.on_action(|_: &NewWindow, cx| open_main_window(cx));
    cx.on_action(|_: &Reload, cx| on_every(cx, MoonframeApp::reload));
    cx.on_action(|_: &BrowseComponents, cx| {
        on_front(cx, |app, cx| app.show_component("", cx));
    });
    cx.on_action(|action: &ShowComponent, cx| {
        on_front(cx, |app, cx| app.show_component(&action.name, cx));
    });
    cx.on_action(|_: &ShowThemes, cx| on_front(cx, MoonframeApp::show_themes));
    plugins::on_actions(cx);
    cx.on_action(|action: &SetAppearance, cx| {
        on_front(cx, |app, cx| app.set_appearance(action.appearance, cx));
    });
    cx.on_action(|_: &AboutApp, cx| on_front(cx, MoonframeApp::show_about));
    cx.on_action(|_: &BuildApp, cx| on_front(cx, MoonframeApp::build_app));
    cx.on_action(|_: &CheckForUpdates, cx| {
        on_front(cx, |app, cx| app.check_for_updates(true, cx));
    });
    cx.on_action(|_: &ToggleBetaReleases, cx| {
        on_front(cx, MoonframeApp::toggle_beta_releases);
    });
    cx.on_action(|_: &UndoChange, cx| on_front(cx, |app, cx| app.step_history(true, cx)));
    cx.on_action(|_: &RedoChange, cx| on_front(cx, |app, cx| app.step_history(false, cx)));
    cx.on_action(|_: &ToggleDevtools, cx| on_front(cx, MoonframeApp::toggle_devtools));
    cx.on_action(|_: &ToggleDeveloperMode, cx| {
        let developer = crate::release();
        crate::set_developer(developer);
        on_every(cx, |app, cx| {
            if !developer && app.inspector.picking {
                app.toggle_inspect(cx);
            }
            if !developer {
                app.close_devtools(cx);
            }
            app.rewatch(cx);
            crate::host_menus::install_for(&app.workspace, cx);
            cx.notify();
        });
        on_front(cx, |app, cx| {
            app.show_toast(
                if developer {
                    "Developer Mode: Components… (⇧⌘K), Inspect Element (⌥⌘I), Developer Tools (⌥⌘J) and Reload Modules (⌘R)"
                } else {
                    "Developer Mode is off"
                },
                cx,
            );
        });
        cx.refresh_windows();
    });
    cx.on_action(|_: &ToggleSlowAnimations, cx| {
        crate::motion::set_slow(!crate::motion::is_slow());
        // The menu shows the switch checked while it is on.
        crate::host_menus::refresh_menus(cx);
        cx.refresh_windows();
    });
}
