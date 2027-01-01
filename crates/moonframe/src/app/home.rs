//! The window an app runs from: its main window, or while that is closed,
//! one that stands alone (an installed launcher's, see `launchers`).
//!
//! Requests, links and provider replies all go through the window an app runs
//! from (`main_window`), so an app away from its main window goes on as it
//! did, with its shell unseen: `app.window` is then hidden, and what the
//! shell does only while it is looked at waits. Opening Simple again, or
//! anything else that needs the shell, gives it a main window back.

use {
    super::*,
    crate::{backends::Backends, hosted::Registry, launchers::Installed, placement},
    gpui_kit::component::Root,
    moonframe_core::Room,
};

/// Whether an app has its main window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Home {
    #[default]
    Main,
    /// It runs from a window that stands alone.
    Away,
    /// It does, and its main window is opening.
    Returning,
}

/// The app that runs with no main window, if one does.
fn away(cx: &App) -> Option<Entity<MoonframeApp>> {
    hub::every(cx)
        .into_iter()
        .find(|app| app.read(cx).home != Home::Main)
}

/// The window `id` closed. When an app ran from it and has another that
/// stands alone, the app goes on from there; false when it does not.
pub(super) fn closed(id: WindowId, cx: &mut App) -> bool {
    let Some(app) = hub::every(cx)
        .into_iter()
        .find(|app| app.read(cx).main_window == id)
    else {
        return false;
    };
    let this = app.read(cx);
    let next = (this.alone.keys())
        .filter_map(|name| this.mod_windows.get(name))
        .copied()
        .find(|handle| handle.window_id() != id && windows::is_open(*handle, cx));
    let Some(next) = next else {
        return false;
    };
    let home = match this.home {
        Home::Main => Home::Away,
        away => away,
    };
    next.update(cx, |_, window, cx| run_from(&app, window, home, cx))
        .is_ok()
}

/// Has `app` run from `window`.
fn run_from(app: &Entity<MoonframeApp>, window: &mut Window, home: Home, cx: &mut App) {
    let id = window.window_handle().window_id();
    let hub = app.read(cx).hub.clone();
    let was = app.read(cx).main_window;
    hub.update(cx, |hub, _| hub.moved(was, id));
    app.update(cx, |app, cx| {
        app.main_window = id;
        app.home = home;
        app.watch_home(window, cx);
        app.system_dark = is_dark(window.appearance());
        app.workspace
            .set_window(home_state(home, app.id, app.chrome, window, cx));
        app.flush("window", cx);
    });
}

/// `app.window` for the shell: hidden while its app is away.
pub(super) fn home_state(
    home: Home,
    id: u64,
    chrome: Chrome,
    window: &Window,
    cx: &App,
) -> WindowState {
    let state = main_state(id, chrome.titlebar, window, cx);
    if home == Home::Main {
        return state;
    }
    // At the size it opens at: a layout for another window's would fold it.
    let (width, height) = chrome.size.unwrap_or((1280., 820.));
    WindowState {
        active: false,
        hidden: true,
        size: Some((width as u32, height as u32)),
        ..state
    }
}

/// Opens the main window of the app that runs without one; false when none
/// does.
pub(super) fn bring_back(cx: &mut App) -> bool {
    let Some(app) = away(cx) else {
        return false;
    };
    // Asked for twice, it opens once.
    if app.read(cx).home == Home::Returning {
        return true;
    }
    let (chrome, place) = app.update(cx, |app, _| {
        app.home = Home::Returning;
        // As at launch: only the first window's place is kept.
        let keeps = app.id == 0
            && app.folders.user.is_some()
            && app.chrome.remember != moonframe_core::Remember::Never;
        let place = keeps.then(|| placement::file(app.folders.profile.as_deref()));
        (app.chrome, place)
    });
    cx.spawn(async move |cx| {
        let read = place.clone();
        let saved = cx
            .background_spawn(async move { placement::load(&read?) })
            .await;
        cx.update(|cx| {
            let options = crate::cli::placed(chrome, saved.as_ref(), cx);
            let returned = app.clone();
            crate::opening::window(
                options,
                move |window, cx| {
                    run_from(&app, window, Home::Main, cx);
                    let focus = app.read(cx).focus.clone();
                    focus.focus(window, cx);
                    let view = cx.new(|cx| MainWindow::new(app, place, window, cx));
                    cx.new(|cx| Root::new(view, window, cx))
                },
                move |opened, cx| match opened {
                    Ok(window) => {
                        cx.activate(true);
                        let Some(room) = returned.update(cx, |app, _| app.room.take()) else {
                            return;
                        };
                        let _ = window.update(cx, |_, window, cx| {
                            growth::grow_within(window, room, |_| Duration::ZERO, cx);
                        });
                    },
                    Err(error) => {
                        tracing::warn!("cannot open the main window: {error}");
                        returned.update(cx, |app, _| app.home = Home::Away);
                    },
                },
                cx,
            );
        });
    })
    .detach();
    true
}

/// What an app starts with, but for its window.
pub(crate) struct Start {
    pub(crate) workspace: Workspace,
    pub(crate) chrome: Chrome,
    pub(crate) folders: Folders,
    pub(crate) backends: Arc<Backends>,
    pub(crate) views: Registry,
}

/// Starts the app in `installed`'s window, with no main one. `start` comes
/// back when there is no such mod any more. `then` runs once it opened, or
/// did not.
pub(crate) fn start_away(
    mut start: Start,
    installed: &Installed,
    then: impl FnOnce(Result<()>, &mut App) + 'static,
    cx: &mut App,
) -> Option<Box<Start>> {
    let name = match start
        .workspace
        .keep_shell_window(&crate::launchers::instance(installed))
    {
        Ok(name) => name,
        Err(error) => {
            tracing::warn!("cannot open {}: {error}", installed.window.of);
            return Some(Box::new(start));
        },
    };
    let frame = crate::mod_window::First {
        name: name.clone(),
        title: installed.name.clone(),
        size: installed.window.size,
        app_id: crate::launchers::app_id(installed),
        chrome: start.chrome,
    };
    let app_id = frame.app_id.clone();
    let made: Rc<std::cell::OnceCell<Entity<MoonframeApp>>> = Rc::default();
    let kept = made.clone();
    let alone = name.clone();
    ModWindow::open_first(
        frame,
        move |window, cx| {
            let app = cx.new(|cx| {
                let mut app = MoonframeApp::at(
                    Home::Away,
                    start.workspace,
                    start.chrome,
                    start.folders,
                    start.backends,
                    start.views,
                    window,
                    cx,
                );
                app.alone.insert(alone, app_id);
                app
            });
            let _ = kept.set(app.clone());
            app
        },
        move |opened, cx| {
            let done = opened.map(|handle| {
                if let Some(app) = made.get() {
                    app.update(cx, |app, _| app.mod_windows.insert(name, handle));
                }
            });
            then(done, cx);
        },
        cx,
    );
    None
}

impl MoonframeApp {
    /// Whether `request` is about the shell's own window while it has none:
    /// the one the app runs from is not its to size or close. The room it
    /// asks for is there once it has its window back.
    pub(super) fn is_for_no_window(&mut self, from: &str, request: &Request) -> bool {
        if self.home == Home::Main || from.split('/').next() != Some(SHELL) {
            return false;
        }
        match request {
            Request::Grow(room) => {
                self.room = matches!(room, Room::AtLeast { .. }).then_some(*room);
                true
            },
            Request::Command(command) => matches!(
                command,
                Command::Minimize
                    | Command::Maximize
                    | Command::ToggleFullscreen
                    | Command::CloseWindow
            ),
            _ => false,
        }
    }

    /// Follows the window the app runs from: its size, whether it is in
    /// front, the system's appearance, and its close button.
    pub(super) fn watch_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home_watch = Self::home_watch(window, cx);
        Self::watch_closing(window, cx);
    }

    pub(super) fn home_watch(window: &mut Window, cx: &mut Context<Self>) -> [Subscription; 3] {
        [
            cx.observe_window_bounds(window, |this, window, cx| {
                this.record_window("window:resize");
                this.sync_window(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                // The user may have allowed or refused notifications in the
                // system's settings while away.
                if window.is_window_active() {
                    crate::alerts::refresh();
                    this.record_window("window:focus");
                } else {
                    this.record_window("window:blur");
                }
                this.sync_window(window, cx);
            }),
            // The system's appearance, which `system` follows as it changes.
            cx.observe_window_appearance(window, |this, window, cx| {
                this.system_dark = is_dark(window.appearance());
                if this.look.appearance == Appearance::System {
                    this.apply_theme(cx);
                } else {
                    // A window of its own light or dark: only what mods read.
                    this.workspace.set_system_dark(this.system_is_dark());
                    this.flush_after_look(cx);
                }
                cx.notify();
            }),
        ]
    }

    /// Brings the app and this main window forward, opening one when it has
    /// none.
    pub(super) fn come_forward(&self, cx: &mut Context<Self>) {
        cx.activate(true);
        if self.home != Home::Main {
            cx.defer(open_main_window);
            return;
        }
        let main = self.main_window;
        if let Some(window) = cx
            .windows()
            .into_iter()
            .find(|window| window.window_id() == main)
        {
            // A panel comes forward under its item.
            let _ = window.update(cx, |_, window, _| {
                if panel::is(window) {
                    panel::show();
                } else {
                    staying::keep(window);
                    window.activate_window();
                }
            });
        }
    }

    /// Opens the window of an installed launcher, or raises it; false when
    /// there is no such mod any more.
    pub(crate) fn open_installed(&mut self, installed: &Installed, cx: &mut Context<Self>) -> bool {
        let instance = crate::launchers::instance(installed);
        let name = match self.workspace.keep_shell_window(&instance) {
            Ok(name) => name,
            Err(error) => {
                tracing::warn!("cannot open {}: {error}", installed.window.of);
                return false;
            },
        };
        self.alone
            .insert(name.clone(), crate::launchers::app_id(installed));
        // An open one keeps the size the user gave it.
        let open =
            (self.mod_windows.get(&name)).is_some_and(|handle| windows::is_open(*handle, cx));
        let size = installed.window.size.filter(|_| !open);
        cx.activate(true);
        let shown = crate::mod_window::Pane { focus: true };
        let title = Some(installed.name.clone());
        self.show_window(&name, None, size, title, Some(shown), cx);
        self.flush("window", cx);
        true
    }
}
