//! The window's one view: the workspace of Luau modules, reloaded when a
//! file in one of the app's folders changes.

use {
    crate::{
        actions::*,
        alerts::Alerts,
        backends::Backends,
        browser::Browsers,
        color::rgba_color,
        gallery::Gallery,
        hosted::{Registry, Views},
        input::Inputs,
        inspect::{self, Inspector, Placed},
        mod_window::ModWindow,
        motion::Motion,
        packages, panel,
        paths::{self, Folders},
        render::{Finished, KeyLayer, Painter, cached::Cached},
        settings,
        theme_picker::ThemePicker,
        themes::{self, Scheme},
    },
    futures::StreamExt as _,
    gpui_kit::{
        component::{ActiveTheme, Theme, ThemeMode, ThemeRegistry, ThemeTokens},
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_core::{
        Action, AppIcon, Appearance, Chrome, Command, Data, Error, Platform, Request, Roots, SHELL,
        Sound, Stylesheet, Titlebar, Token, WindowRequest, WindowState, Workspace,
    },
    moonframe_providers::{Natives, Providers},
    notify::{RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        collections::HashMap,
        path::{Path, PathBuf},
        rc::Rc,
        sync::Arc,
        time::Duration,
    },
};

#[cfg(feature = "terminal")]
use {crate::terminal::Terminals, listeners::wake_on_output};

// keep-sorted start
mod acting;
mod activity;
#[cfg(any(feature = "acp", feature = "chat"))]
mod agents;
mod appearance;
mod block_picking;
mod capturing;
mod corners;
mod devtools;
mod dialogs;
mod entries;
mod fonts;
mod growth;
pub(crate) mod guard;
mod history;
mod hub;
mod icon;
pub(crate) mod links;
mod listeners;
mod live;
mod live_settings;
mod luau_mount;
mod machine;
mod main_window;
mod measuring;
mod menu;
mod menu_bar;
mod notifications;
mod omarchy;
mod panes;
mod pdfs;
mod picking;
pub(crate) mod plugins;
mod problems;
#[cfg(all(feature = "fs", target_os = "macos"))]
mod promises;
mod quick_inspect;
mod requests;
mod scratch_windows;
mod selecting;
mod sharing;
pub(crate) mod staying;
mod text;
mod toasts;
mod updates;
mod variant_tries;
mod view;
mod watch;
mod window_closed;
mod window_state;
mod windows;
mod zooming;
#[cfg(any(feature = "acp", feature = "chat"))]
pub(crate) use acting::Chosen;
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) use picking::selection_file;
pub(crate) use {
    acting::{Which, Windows},
    activity::shortcut_chord,
    fonts::list_ahead as list_fonts_ahead,
};

pub use hub::open_main_window;
pub(crate) use {
    hub::{Hub, Launch, every as main_windows},
    listeners::display_number,
    main_window::MainWindow,
    window_state::{window_state, window_state_under},
    zooming::zoom_every,
};
// keep-sorted end

use {
    appearance::Look,
    listeners::{deliver_from_views, flush_on_quit, report},
    menu::{is_dark, name_of, stock_preview},
    watch::watching,
};

/// Editors save in several steps; wait this long and take the burst as one.
const SETTLE: Duration = Duration::from_millis(120);
/// How long a toast shows.
const TOAST: Duration = Duration::from_millis(1600);
/// How long a notification shown as a toast does: it has more to read.
const NOTICE: Duration = Duration::from_secs(5);
/// gpui-component's stock 16px reads large in a dense tool window.
const DEFAULT_FONT_SIZE: Pixels = px(14.);

pub(crate) struct MoonframeApp {
    #[cfg(feature = "desktop")]
    desktop: Option<moonframe_providers::desktop::DesktopSession>,
    pub(crate) workspace: Workspace,
    /// What the window was opened with; it can't change while it is open.
    chrome: Chrome,
    /// What the shell last asked for, to say once that it waits for a restart.
    asked: Chrome,
    /// The pointer went down on a `drag = true` stack, and moving it now
    /// moves the window.
    pub(crate) drag: bool,
    /// Picking an element for an agent, and what was picked.
    pub(crate) inspector: Inspector,
    /// The agents at work in this window, which it shows.
    pub(crate) presence: crate::presence::Presence,
    /// The stylesheet's and providers' problems: open, or dismissed.
    problem_state: problems::Problems,
    /// What the window hits, written for `--check` (see `crate::live`).
    live: crate::live::Live,
    /// The shells `ui.terminal` elements show.
    #[cfg(feature = "terminal")]
    pub(crate) terminals: Terminals,
    /// Saves what mods keep across launches; `None` keeps nothing.
    /// The pages `ui.browser` elements show.
    pub(crate) browsers: Browsers,
    /// The text `ui.input` fields edit.
    pub(crate) inputs: Inputs,
    /// The app's own views `ui.view` elements show.
    pub(crate) views: Views,
    /// The component the browser shows, and its window while it is open.
    chosen: String,
    gallery: Option<WindowHandle<component::Root>>,
    /// The themes and appearance picked, the same in every main window;
    /// whether the system is dark; and the picker's window while it is
    /// open.
    look: Look,
    system_dark: bool,
    themes: Option<WindowHandle<component::Root>>,
    /// Mods open in windows of their own (`window = "<mod>"`), by name.
    mod_windows: HashMap<String, WindowHandle<component::Root>>,
    /// The scratch windows open (`app:window` with a folder), by mod.
    pub(crate) scratch: HashMap<String, scratch_windows::Scratch>,
    /// For each mod window, the mods to tell as it closes, and what.
    pub(crate) window_closed: HashMap<WindowId, Vec<(String, Data)>>,
    /// Whether the mods are hearing a window close now: what they ask
    /// opens no window.
    hearing_closed: bool,
    /// The built-in app, the user's folder, and the profile, from which the
    /// app's layers are found again when the user installs a package.
    folders: Folders,
    /// The layers to lay the app over in place of `folders`', for a window
    /// drawn over layers its caller chose (`render_entry`).
    layers: Option<Roots>,
    /// Theme settings in the profile's `settings.toml` or the user's.
    settings: Option<PathBuf>,
    /// A short note at the bottom, such as "Copied", and which one it is,
    /// so an older note's timer does not hide a newer one.
    toast: Option<(u64, SharedString)>,
    /// The notification a toast shows in place of the system's (by the
    /// toast's id): who posted it and its `id`, told when it is clicked.
    toast_notice: Option<(u64, String, Option<String>)>,
    /// Monotonic toast ids prevent reuse while older timers are pending.
    toasts: u64,
    /// A bundle is being built (Build App Bundle).
    building: bool,
    /// Checking for, or installing, an update.
    #[cfg(feature = "updates")]
    updating: updates::Updating,
    /// When a mod last asked for a reload (`app:command`).
    requested_reload: Option<std::time::Instant>,
    first_frame: Option<std::time::Instant>,
    /// The sounds and notifications mods ask for.
    alerts: Alerts,
    focus: FocusHandle,
    /// Where each animated pane is in its transition.
    motion: Motion,
    cached: Cached,
    /// What the app's main windows share, the providers among it; and
    /// this window's number there, where provider replies for it go.
    pub(crate) hub: Entity<Hub>,
    id: u64,
    /// The repository of the terminal last used, which providers follow.
    #[cfg(feature = "terminal")]
    pub(crate) project: crate::project::Project,
    /// The theme's own settings, restored when a stylesheet stops setting them.
    defaults: Defaults,
    /// Snapshots of the window's own folder, for Undo Last Change; `None`
    /// without a user's folder or git.
    history: Option<Arc<crate::history::Kept>>,
    /// Tailor's local interaction log; `None` without a user's folder.
    activity: Option<Arc<moonframe_activity::ActivityLog>>,
    /// True only while dispatching a direct user click/key on `devtools-activity`,
    /// gating privileged `app:devtools` activity mutations against other mods.
    activity_user_gesture: bool,
    /// Dropping it stops the events.
    _watcher: Option<RecommendedWatcher>,
    _settings_watcher: Option<RecommendedWatcher>,
    #[cfg(all(feature = "fs", target_os = "macos"))]
    file_surface: promises::FileSurface,
    quick_inspect: quick_inspect::Shortcut,
    devtools: devtools::Tools,
    _omarchy: Option<RecommendedWatcher>,
    /// The main window, the one this view draws.
    main_window: WindowId,
    /// The mod holding back closing and quitting, if one is.
    close_guard: Option<guard::CloseGuard>,
    awake: crate::awake::Awake,
    /// The open popovers and overlays each window's last frame drew, which
    /// take their `keys` before anything else in that window only.
    pub(crate) key_layers: HashMap<WindowId, Vec<KeyLayer>>,
    /// The rows and columns with keys each window's last frame drew,
    /// which take them while focus is inside.
    pub(crate) focus_keys: HashMap<WindowId, Vec<crate::render::FocusKeys>>,
    /// Sends keys to the topmost overlay or popover, else a focused
    /// terminal, before key bindings see them.
    _keys: Subscription,
    /// The number of the last tab `moonframe pane new` opened, which names
    /// it: each one's is higher, even for two in the same millisecond.
    last_pane: i64,
    /// The text the user last selected in a document, for `app:text`.
    selected: Option<moonframe_core::Selected>,
}

struct Defaults {
    font_size: Pixels,
    font_family: SharedString,
    mono_font_size: Pixels,
    mono_font_family: SharedString,
    radius: Pixels,
}

impl MoonframeApp {
    /// The window's view of `workspace`, in a window opened with `chrome`;
    /// `folders` are the ones it was opened from, and `views` the host
    /// views the app registered. It joins the app's [`Hub`], installed
    /// first.
    pub(crate) fn new(
        mut workspace: Workspace,
        chrome: Chrome,
        folders: Folders,
        backends: Arc<Backends>,
        views: Registry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[allow(clippy::expect_used)]
        let hub = hub::hub_of(cx).expect("the hub is installed before a main window opens");
        #[cfg(feature = "desktop")]
        let desktop = hub
            .read(cx)
            .desktop()
            .map(|host| host.session(&mut workspace));
        let joined = Hub::join(
            &hub,
            window.window_handle().window_id(),
            cx.weak_entity(),
            cx,
        );
        let theme = cx.theme();
        // As at 100%: another main window finds the theme already zoomed.
        let zoom = crate::zoom::scale();
        let defaults = Defaults {
            font_size: DEFAULT_FONT_SIZE,
            font_family: theme.font_family.clone(),
            mono_font_size: theme.mono_font_size / zoom,
            mono_font_family: fonts::default_mono(cx, &theme.mono_font_family),
            radius: theme.radius / zoom,
        };
        workspace.set_dark(theme.is_dark());
        workspace.set_window(window_state(chrome.titlebar, window, cx));
        // The app's name, as the menu bar shows it: `app.title`.
        workspace.set_host("title", Data::from(crate::title()));
        // What the providers shared before this window opened.
        for (key, (data, input)) in joined.latest {
            workspace.set_host_input(&key, data, input);
        }
        report(&workspace);
        cx.observe_window_bounds(window, |this, window, cx| {
            this.record_window("window:resize");
            this.sync_window(window, cx);
        })
        .detach();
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
        })
        .detach();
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
        })
        .detach();
        let watcher = watching(&workspace, &folders, cx);
        workspace.set_luau_waker(luau_mount::wake(cx));
        let messages = deliver_from_views(cx);
        crate::video::deliver_to(window.window_handle().window_id(), messages.clone());
        #[cfg(all(feature = "video", target_os = "macos"))]
        cx.on_release(|this, cx| crate::video::now_playing::close(this.main_window, cx))
            .detach();
        let views = Views::new(views, messages);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        bind_menu_keys(workspace.menus(), cx);
        crate::host_menus::install_for(&workspace, cx);
        // Another window's terminals are local shells that end with it:
        // the first one's keep theirs, by the same names.
        #[cfg(feature = "terminal")]
        let terminals = Terminals::new(backends, wake_on_output(cx), joined.first);
        #[cfg(not(feature = "terminal"))]
        let _ = (backends, joined.first);
        #[cfg(feature = "terminal")]
        let project = crate::project::Project::start(
            (folders.user.as_ref()).map(|_| crate::project::kept_file(folders.profile.as_deref())),
            cx,
        );
        flush_on_quit(cx);
        Self::watch_closing(window, cx);
        Self::watch_displays(cx);
        // A variant run saves no choice of the user's.
        let settings = folders
            .settings()
            .into_iter()
            .next()
            .filter(|_| !crate::variants::running());
        // Watch before reading, so a swap during startup cannot be missed.
        let omarchy = omarchy::watching(cx);
        themes::omarchy::load();
        // Another window looks as those open do, saved or not.
        let look = joined
            .look
            .unwrap_or_else(|| Look::saved(&folders, omarchy.is_some()));
        show_appearance(look.appearance);
        let settings_watcher = live_settings::watching(&folders, cx);
        let mut app = Self {
            #[cfg(feature = "terminal")]
            terminals,
            browsers: Browsers::new(crate::browser::wake_on_report(cx))
                .keeping_storage(
                    folders
                        .user
                        .as_ref()
                        .map(|_| crate::browser::storage_folder(folders.profile.as_deref())),
                )
                .keeping_sign_ins(
                    folders
                        .user
                        .as_ref()
                        .map(|_| crate::browser::sign_ins_folder(folders.profile.as_deref())),
                ),
            inputs: Inputs::default(),
            views,
            #[cfg(feature = "desktop")]
            desktop,
            workspace,
            chrome,
            asked: chrome,
            drag: false,
            inspector: Inspector::default(),
            presence: crate::presence::Presence::default(),
            problem_state: problems::Problems::default(),
            live: crate::live::Live::new(folders.user.is_some(), joined.id, watcher.is_some()),
            chosen: String::new(),
            gallery: None,
            look,
            system_dark: is_dark(window.appearance()),
            themes: None,
            mod_windows: HashMap::new(),
            scratch: HashMap::new(),
            window_closed: HashMap::new(),
            hearing_closed: false,
            folders,
            layers: None,
            settings,
            toast: None,
            toast_notice: None,
            toasts: 0,
            building: false,
            #[cfg(feature = "updates")]
            updating: Default::default(),
            requested_reload: None,
            first_frame: tracing::enabled!(target: "moonframe::perf", tracing::Level::DEBUG)
                .then(std::time::Instant::now),
            alerts: Alerts::default(),
            focus,
            motion: Motion::default(),
            cached: Cached::default(),
            hub: joined.hub,
            id: joined.id,
            #[cfg(feature = "terminal")]
            project,
            defaults,
            main_window: window.window_handle().window_id(),
            close_guard: None,
            awake: Default::default(),
            key_layers: HashMap::new(),
            focus_keys: HashMap::new(),
            history: joined.history,
            activity: joined.activity,
            activity_user_gesture: false,
            _watcher: watcher,
            _settings_watcher: settings_watcher,
            #[cfg(all(feature = "fs", target_os = "macos"))]
            file_surface: Default::default(),
            quick_inspect: Default::default(),
            devtools: Default::default(),
            _omarchy: omarchy,
            _keys: crate::keys::intercept(cx),
            last_pane: 0,
            selected: None,
        };
        app.load_measure();
        app.load_zoom(cx);
        // `app.window` at the zoom just loaded, before the views draw.
        app.workspace
            .set_window(window_state(app.chrome.titlebar, window, cx));
        cx.observe_self(Self::schedule_report).detach();
        app.load_inspect_shortcut(cx);
        app.apply_theme(cx);
        // What the mods' `init` sent providers as they started.
        app.forward("start", cx);
        #[cfg(any(feature = "acp", feature = "chat"))]
        app.sweep_agents();
        app
    }

    /// Puts the picked theme (or the one previewed), then the stylesheet's
    /// fonts, radius, and color overrides into the global theme, so
    /// gpui-component controls follow them too. Starts from the stock theme
    /// each time, so a removed override goes away. A picked theme brings its
    /// own colors, so the stylesheet's apply to the stock look alone.
    fn apply_theme(&mut self, cx: &mut App) {
        let dark = self.dark();
        // A theme shows in the appearance it is made for; in the other the
        // stock look does, and the theme stays picked.
        let scheme = themes::shown(self.look.preview, self.scheme(dark), dark);
        let config = scheme.map(|scheme| Rc::new(scheme.config()));
        let was_dark = cx.theme().is_dark();
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        let registry = ThemeRegistry::global(cx);
        let (light, dark) = (
            registry.default_light_theme().clone(),
            registry.default_dark_theme().clone(),
        );
        let theme = Theme::global_mut(cx);
        theme.light_theme = light;
        theme.dark_theme = dark;
        match &config {
            Some(config) if config.mode.is_dark() => theme.dark_theme = config.clone(),
            Some(config) => theme.light_theme = config.clone(),
            None => {},
        }
        Theme::change(mode, None, cx);
        #[cfg(feature = "terminal")]
        self.terminals.set_palette(scheme.map(Scheme::palette));
        let sheet: &Stylesheet = self.workspace.stylesheet();
        let theme = Theme::global_mut(cx);
        // At the page zoom, as every length a mod gives is (`crate::zoom`).
        let zoom = crate::zoom::scale();
        theme.font_size = sheet.font_size.map_or(self.defaults.font_size, px) * zoom;
        theme.font_family = sheet
            .font_family
            .clone()
            .map_or_else(|| self.defaults.font_family.clone(), SharedString::from);
        theme.mono_font_size = sheet.mono.size.map_or(self.defaults.mono_font_size, px) * zoom;
        theme.mono_font_family = sheet.mono.family.clone().map_or_else(
            || self.defaults.mono_font_family.clone(),
            SharedString::from,
        );
        theme.radius = sheet.radius.map_or(self.defaults.radius, px) * zoom;
        let dark = theme.is_dark();
        let overrides = if scheme.is_some() {
            &[][..]
        } else {
            &sheet.overrides[..]
        };
        for (token, shade) in overrides {
            let color = rgba_color(if dark {
                shade.dark
            } else {
                shade.light
            });
            let colors = &mut theme.colors;
            match token {
                Token::Background => colors.background = color,
                Token::Foreground => colors.foreground = color,
                Token::Muted => colors.muted = color,
                Token::MutedForeground => colors.muted_foreground = color,
                Token::Sidebar => colors.sidebar = color,
                Token::Card => colors.popover = color,
                Token::Secondary => colors.secondary = color,
                Token::Border => {
                    colors.border = color;
                    colors.sidebar_border = color;
                },
                Token::Accent => {
                    colors.primary = color;
                    colors.primary_hover = color.opacity(0.9);
                    colors.primary_active = color;
                    colors.button_primary = color;
                    colors.button_primary_hover = color.opacity(0.9);
                    colors.button_primary_active = color;
                    colors.ring = color.opacity(0.5);
                },
                Token::AccentForeground => {
                    colors.primary_foreground = color;
                    colors.button_primary_foreground = color;
                },
                Token::Success => colors.success = color,
                Token::Warning => colors.warning = color,
                Token::Danger => colors.danger = color,
                Token::ListHover => colors.list_hover = color,
                Token::ListActive => colors.list_active = color,
            }
        }
        theme.tokens = ThemeTokens::from(&theme.colors);
        Theme::sync_base(cx);
        cx.refresh_windows();
        if dark != was_dark {
            self.workspace.set_dark(dark);
        }
        self.workspace.set_system_dark(self.system_is_dark());
        let stock = |dark| stock_preview(&self.workspace.stylesheet().overrides, dark);
        let fields = std::collections::BTreeMap::from([
            ("theme".to_owned(), Data::from(self.theme_name())),
            (
                "light_theme".to_owned(),
                Data::from(name_of(self.look.light_scheme)),
            ),
            (
                "dark_theme".to_owned(),
                Data::from(name_of(self.look.dark_scheme)),
            ),
            (
                "themes".to_owned(),
                themes::listing(stock(false), stock(true)),
            ),
        ]);
        self.workspace.set_appearance(self.look.appearance, fields);
        self.flush_after_look(cx);
    }

    /// Makes the window light, dark, or follow the system, keeping the
    /// themes picked, and saves the choice for the next run.
    pub(crate) fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.look.appearance = appearance;
        self.look.preview = None;
        self.apply_theme(cx);
        self.share_look(cx);
        show_appearance(appearance);
        crate::host_menus::install_for(&self.workspace, cx);
        if let Some(path) = &self.settings
            && let Err(problem) = settings::save(path, &[(settings::APPEARANCE, appearance.name())])
        {
            tracing::warn!("cannot save the appearance: {problem}");
        }
        cx.notify();
    }

    /// Whether the window is dark.
    pub(crate) fn dark(&self) -> bool {
        self.look.appearance.is_dark(self.system_is_dark())
    }

    /// Whether the system is dark, whatever the window is. On Omarchy it is
    /// as dark as its theme, which may tell the desktop so only after it has
    /// changed.
    fn system_is_dark(&self) -> bool {
        let omarchy = themes::omarchy::current().map(Scheme::dark);
        omarchy.unwrap_or(self.system_dark)
    }

    /// The theme picked for dark windows, or for light ones.
    fn scheme(&self, dark: bool) -> Option<&'static Scheme> {
        if dark {
            self.look.dark_scheme
        } else {
            self.look.light_scheme
        }
    }

    /// The name of the theme picked for the appearance the window is in.
    pub(crate) fn theme_name(&self) -> &'static str {
        name_of(self.scheme(self.dark()))
    }

    /// Shows the theme `name` without picking it, or the picked one again
    /// when `None`.
    pub(crate) fn preview_theme(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        let preview = name.map(themes::find);
        if preview == self.look.preview {
            return;
        }
        self.look.preview = preview;
        self.apply_theme(cx);
        self.share_look(cx);
        cx.notify();
    }

    /// Opens the theme picker's window, or raises it.
    pub(crate) fn show_themes(&mut self, cx: &mut Context<Self>) {
        // After this update, as for the component browser.
        let app = cx.entity();
        windows::after_opening(cx, move |cx| {
            let open = (app.read(cx).themes).filter(|picker| windows::is_open(*picker, cx));
            match open {
                Some(picker) => {
                    let _ = picker.update(cx, |_, window, _| window.activate_window());
                },
                None => ThemePicker::open(
                    app.clone(),
                    move |picker, cx| app.update(cx, |app, _| app.themes = picker),
                    cx,
                ),
            }
        });
    }

    pub(crate) fn dispatch(
        &mut self,
        from: &str,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_via(
            from,
            action,
            moonframe_activity::Via::Click,
            None,
            window,
            cx,
        );
    }

    /// Sends `msg` to the mod `owner`'s own `update`, from the host: what
    /// one of its browsers reported.
    pub(crate) fn deliver(&mut self, owner: &str, msg: Data, cx: &mut Context<Self>) {
        self.workspace.send(owner, owner, msg);
        self.flush(owner, cx);
    }

    /// Passes on what the mods sent providers, and draws again.
    fn flush(&mut self, from: &str, cx: &mut Context<Self>) {
        self.forward(from, cx);
        report(&self.workspace);
        cx.notify();
    }

    fn run(&mut self, from: &str, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        // A panel hides; it is never minimized, closed or opened twice.
        match panel::route(command, window) {
            Some(panel::Route::Hide) => {
                panel::hide();
                return;
            },
            Some(panel::Route::Show) => {
                panel::show();
                return;
            },
            None => {},
        }
        match command {
            // Unless a mod in any window holds it back.
            Command::Quit => cx.defer(guard::quit),
            Command::Relaunch => cx.defer(guard::relaunch),
            Command::Reload => self.reload(cx),
            // The other of light and dark, whatever the system is.
            Command::ToggleTheme => {
                self.record_window("window:theme");
                self.set_appearance(
                    if self.dark() {
                        Appearance::Light
                    } else {
                        Appearance::Dark
                    },
                    cx,
                );
            },
            Command::Minimize => window.minimize_window(),
            Command::Maximize => window.zoom_window(),
            Command::ToggleFullscreen => window.toggle_fullscreen(),
            Command::CloseWindow if self.held(guard::Closing::Window, cx) => {},
            Command::CloseWindow if self.stays(window, cx) => {},
            Command::CloseWindow => window.remove_window(),
            Command::ShowPlugins => self.show_plugins(cx),
            Command::ShowThemes => self.show_themes(cx),
            Command::Inspect => self.inspect_for(from, cx),
            Command::InspectLayout => self.inspect_layout_for(from, cx),
            Command::CheckForUpdates => self.check_for_updates(true, cx),
            Command::ForgetSignIns => crate::browser::forget_sign_ins(window, cx),
            Command::NewWindow => cx.defer(open_main_window),
            Command::Activate => {
                cx.activate(true);
                window.activate_window();
            },
        }
    }

    /// Shares the window's state with the views as `app.window`.
    fn sync_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            staying::active(window);
            let id = self.id;
            self.hub.update(cx, |hub, _| hub.raise(id));
            if window.focused(cx).is_none() {
                self.focus.focus(window, cx);
            }
            self.workspace
                .set_modifiers(crate::render::held_modifiers(&window.modifiers()));
        } else {
            // Leaving the window (e.g. Cmd-Tab) clears held modifiers so
            // `app.modifiers` and `carry_on` never stay stuck.
            self.workspace
                .set_modifiers(crate::render::held_modifiers(&Modifiers::none()));
        }
        self.workspace
            .set_window(window_state(self.chrome.titlebar, window, cx));
        // What the views mounted for it may want providers, or have sent.
        self.flush("window", cx);
    }

    /// Shares held modifier keys as `app.modifiers` and wakes the window so
    /// modifier-gated `carry_on` elements arm or disarm immediately.
    pub(crate) fn sync_modifiers(&mut self, modifiers: Modifiers, cx: &mut Context<Self>) {
        let held = crate::render::held_modifiers(&modifiers);
        if self.workspace.set_modifiers(held) {
            self.flush("modifiers", cx);
        }
    }

    /// Starts the providers the views now want, and passes on what the mods
    /// sent providers: after a click, and after whatever else runs mods (a
    /// start, a reload, a provider's data), so a request from `init` or a
    /// topic is not left waiting for a click.
    fn forward(&mut self, from: &str, cx: &mut Context<Self>) {
        self.forward_requests(from, None, cx);
    }

    fn forward_requests(
        &mut self,
        from: &str,
        reloaded: Option<watch::ReloadScope<'_>>,
        cx: &mut Context<Self>,
    ) {
        // Includes the initial workspace and updates that need no paint.
        self.schedule_report(cx);
        // What the views read and the mods hear now may want a provider
        // that hasn't started; one a message is for starts as it is sent.
        let wanted = self.workspace.wanted_providers();
        let outbox = self.workspace.take_causal_outbox();
        let id = self.id;
        self.hub
            .update(cx, |hub, _| hub.send(id, wanted, outbox, from));
        let mut requests = self.workspace.take_requests();
        self.refuse_reopening(&mut requests, cx);
        self.sweep_menu_bar(reloaded, &requests, cx);
        self.sweep_holds(cx);
        // A reload runs `init` again, as a new window does: one that
        // asks for either would loop, so what `init` asks as the app (or a
        // window) starts or reloads reloads nothing and opens no window.
        if from == "start" || reloaded.is_some() {
            requests.retain(|(asker, request)| {
                let looping = match request {
                    Request::Command(Command::Reload) => Some("a reload"),
                    Request::Command(Command::NewWindow) => Some("a new window"),
                    Request::Command(Command::Relaunch) => Some("a relaunch"),
                    _ => None,
                };
                if let Some(what) = looping {
                    tracing::warn!("{asker}: {what} asked for as the app loads is ignored");
                }
                looping.is_none()
            });
        }
        if !requests.is_empty() {
            let gesture = self.activity_user_gesture;
            self.carry_out(requests, gesture, cx);
        }
        // After the requests carried out above: whether the panel's item is there.
        cx.defer(panel::check);
        // Whatever ran the mods (a click, a provider's data) may have
        // ticked a menu item.
        if self.workspace.take_menus_changed() {
            crate::host_menus::install_for(&self.workspace, cx);
        }
    }

    /// Does what mods asked of the app (`to = "app:<what>"`), once the
    /// update that asked is done, in the main window: a command there
    /// runs as a control's `command` would.
    fn carry_out(
        &mut self,
        requests: Vec<(String, Request)>,
        activity_gesture: bool,
        cx: &mut Context<Self>,
    ) {
        let main = self.main_window;
        let app = cx.entity();
        cx.defer(move |cx| {
            for (from, request) in requests {
                let target = match &request {
                    Request::Edit(edit) => app
                        .read(cx)
                        .inputs
                        .window(&from, &edit.field)
                        .unwrap_or(main),
                    _ => main,
                };
                let Some(window) = cx
                    .windows()
                    .into_iter()
                    .find(|window| window.window_id() == target)
                else {
                    continue;
                };
                let _ = window.update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.activity_user_gesture = activity_gesture;
                        app.request(&from, request, window, cx);
                        app.activity_user_gesture = false;
                        app.flush("app", cx);
                    });
                });
            }
        });
    }

    /// A notification the mod `from` posted was clicked: brings the app
    /// and its window forward and tells the mod, on `app/notification`:
    /// `{ id, clicked = true }`.
    fn notification_clicked(&mut self, from: &str, id: Option<String>, cx: &mut Context<Self>) {
        self.come_forward(cx);
        let clicked = std::collections::BTreeMap::from([
            ("id".to_owned(), id.map_or(Data::Nil, Data::String)),
            ("clicked".to_owned(), Data::Bool(true)),
        ]);
        self.workspace
            .app_topic("notification", from, Data::Map(clicked));
        self.flush("notification", cx);
    }

    /// Brings the app and this main window forward.
    fn come_forward(&self, cx: &mut Context<Self>) {
        cx.activate(true);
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

    /// The toast was clicked: when it shows a notification, as a click on
    /// the system's one would be.
    fn click_toast(&mut self, cx: &mut Context<Self>) {
        let shown = self.toast.as_ref().map(|(id, _)| *id);
        let Some((id, from, notice)) = self.toast_notice.take() else {
            return;
        };
        if Some(id) != shown {
            return;
        }
        self.toast = None;
        self.notification_clicked(&from, notice, cx);
    }

    /// Lays the app over `layers` (with its entries) from now on, rather
    /// than over the layers its folders give.
    #[cfg(feature = "capture")]
    pub(crate) fn keep_layers(&mut self, layers: Roots) {
        self.layers = Some(layers);
    }

    /// Lays the app over again when the registered entries change, over the
    /// layers it has: this reads no list of packages. Mods and providers
    /// that stay keep running, and the new folders are watched. False if
    /// the entries are the same.
    pub(crate) fn reload_entries(&mut self, cx: &mut Context<Self>) -> bool {
        let base = (self.layers.as_ref()).unwrap_or(self.workspace.roots());
        let base = base.clone();
        let roots = self.hub.read(cx).entry_roots(base);
        if &roots == self.workspace.roots() {
            return false;
        }
        self.lay(&roots, Workspace::set_roots, cx);
        self.reload_providers(|providers| providers.set_roots(roots), cx);
        true
    }

    /// Shows the app over `roots`, which `load` gives its workspace.
    fn lay(
        &mut self,
        roots: &Roots,
        load: impl FnOnce(&mut Workspace, Roots),
        cx: &mut Context<Self>,
    ) {
        tracing::info!("packages changed: {roots}");
        crate::render::images::forget();
        self.cancel_source_files();
        load(&mut self.workspace, roots.clone());
        crate::assets::reload_app_folders(roots.clone(), cx);
        self.forward_requests("packages", Some(watch::ReloadScope::All), cx);
        self.rewatch(cx);
        bind_menu_keys(self.workspace.menus(), cx);
        crate::host_menus::install_for(&self.workspace, cx);
        self.apply_theme(cx);
        report(&self.workspace);
        self.live.reloaded(self._watcher.is_some());
    }

    /// Restarts the providers whose folders changed, rebuilding wasm ones,
    /// and stops sharing the data of providers that are gone, in every
    /// window; `change` says from where.
    fn reload_providers(&mut self, change: impl FnOnce(&mut Providers), cx: &mut Context<Self>) {
        let (gone, shared) = self.hub.update(cx, |hub, _| hub.reload_providers(change));
        for name in &gone {
            self.workspace.clear_host(name, None);
        }
        cx.notify();
        let me = self.id;
        cx.defer(move |cx| {
            hub::deliver(shared, cx);
            for app in hub::every(cx) {
                app.update(cx, |app, cx| {
                    if app.id != me {
                        for name in &gone {
                            app.workspace.clear_host(name, None);
                        }
                        cx.notify();
                    }
                });
            }
        });
    }
}
