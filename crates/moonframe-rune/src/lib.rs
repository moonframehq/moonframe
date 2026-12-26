//! The Moonframe window drawn with Rune. It reads the same checked [`Node`]
//! trees as the GPUI renderer in `crates/moonframe`, so one Luau source, its
//! components and its stylesheet draw on either: this crate only turns those
//! trees into Rune elements and hands clicks and edits back to the
//! [`Workspace`].
//!
//! The app chooses with a Cargo feature; see `crates/moonframe-app`. What
//! isn't drawn here shows as a marker naming the element (see
//! `render::leaves`), `docs/rune-coverage.md` lists how each component fares,
//! and [`COMPILED`] tells Luau what this build has.
//!
//! [`Node`]: moonframe_core::Node

// keep-sorted start
#[path = "../../moonframe/src/agent_files.rs"]
#[allow(dead_code, reason = "shared with `moonframe`, which uses more of it")]
mod agent_files;
#[cfg_attr(not(any(target_os = "macos", windows)), path = "browser_left_out.rs")]
mod browser;
#[cfg(all(test, unix))]
mod coverage;
#[cfg(feature = "desktop")]
mod desktop;
mod devtools;
#[path = "../../moonframe/src/dock.rs"]
#[allow(dead_code, reason = "shared with `moonframe`, which uses more of it")]
mod dock;
#[path = "../../moonframe/src/embed.rs"]
#[allow(dead_code, reason = "shared with `moonframe`, which uses more of it")]
mod embed;
mod entries;
mod fields;
mod icons;
mod inspect;
mod keys;
mod launch;
mod list_anchor;
mod map;
mod menus;
mod natives;
mod opens;
#[path = "../../moonframe/src/persist.rs"]
mod persist;
mod poll;
#[path = "../../moonframe/src/profiles.rs"]
#[allow(dead_code, reason = "shared with `moonframe`, which uses more of it")]
mod profiles;
mod render;
#[cfg(all(
    test,
    not(feature = "sealed"),
    any(target_os = "macos", target_os = "linux")
))]
#[path = "../../moonframe/examples/review/controller.rs"]
mod review_controller;
#[path = "../../moonframe/src/settings.rs"]
#[allow(dead_code, reason = "shared with `moonframe`, which uses more of it")]
mod settings;
mod style;
mod terminal;
#[cfg(all(test, unix))]
mod tests;
mod theme;
#[cfg_attr(not(unix), path = "video_left_out.rs")]
mod video;
mod watch;
mod window_state;
mod windows;
// keep-sorted end

#[cfg(feature = "desktop")]
pub use moonframe_providers::desktop::{DesktopBinding, DesktopCapabilities};
use {
    launch::setup,
    moonframe_core::{
        APP, Action, Appearance, Command, DEMO, Error, ListWindow, PROVIDER, Persist, Pick,
        PickKind, Platform, Request, Roots, Titlebar, WindowPlace, WindowRequest, WindowState,
        Workspace,
    },
    moonframe_packages::{identity, packages, paths},
    moonframe_providers::{Event, Events, Natives, Providers},
    rune::{AppHandle, Cx, El, FileDialogOptions, ImageCache, TextEdit, Tx, Waker},
    std::{
        cell::{Cell, RefCell},
        collections::{BTreeMap, BTreeSet, HashMap},
        path::PathBuf,
        rc::Rc,
        sync::{
            Arc,
            mpsc::{Receiver, channel},
        },
        time::{Duration, Instant},
    },
};
pub use {
    launch::{Moonframe, View},
    moonframe_core::{self, Data, ListSource, SharedList},
    moonframe_providers::{
        AsyncHostCapability, AsyncNative, Caller, Capabilities, Handle, HostCallLimits,
        HostCapability, Native, Portable,
        window_agent::{AgentClient, EditPermission, WindowAgent},
    },
    rune, rust_embed,
};

/// Capabilities a mod reads as `app.capabilities`, by the names of the GPUI
/// build's features, and this backend's own name.
const COMPILED: &[(&str, bool)] = &[
    // keep-sorted start
    ("acp", true),
    ("alacritty", true),
    ("audio", true),
    ("browser", cfg!(any(target_os = "macos", windows))),
    ("chat", true),
    ("chat-ui", cfg!(feature = "chat-ui")),
    ("chat-ui-activity", cfg!(feature = "chat-ui-activity")),
    ("chat-ui-composer", cfg!(feature = "chat-ui-composer")),
    ("chat-ui-embeds", cfg!(feature = "chat-ui-embeds")),
    ("chat-ui-messages", cfg!(feature = "chat-ui-messages")),
    ("chat-ui-nav", cfg!(feature = "chat-ui-nav")),
    ("chat-ui-people", cfg!(feature = "chat-ui-people")),
    ("chat-ui-voice", cfg!(feature = "chat-ui-voice")),
    ("desktop", cfg!(feature = "desktop")),
    ("docs", true),
    ("forge", true),
    ("git", true),
    ("map", true),
    ("markdown", true),
    ("messaging", true),
    ("rune", true),
    ("shell", true),
    ("speech", true),
    ("terminal", true),
    ("usage", true),
    ("video", cfg!(unix)),
    ("wasm", true),
    // keep-sorted end
];

/// Rows built beyond those showing, on each side, as the GPUI list does.
const OVERSCAN: usize = 16;
/// Poll sees the previous frame's offset. Refill while the built rows can
/// still cover a wheel step of up to three rows in either direction.
const REFILL_MARGIN: usize = 3;

/// A text field's edit state, kept across renders by its key.
#[derive(Default)]
pub(crate) struct Field {
    pub(crate) edit: TextEdit,
    /// The last `value` the mod passed: only a new one replaces the text.
    pub(crate) passed: Option<String>,
    /// `focus` as last drawn: it takes the keyboard as it turns true.
    pub(crate) asked_focus: bool,
    /// It had the keyboard when last looked at.
    pub(crate) had_focus: bool,
    /// Who hears `blur`, and what they are sent: sender, mod and message.
    pub(crate) blur: Option<(String, String, Data)>,
    /// Who hears `select` and `change`, as last drawn.
    pub(crate) select: Option<fields::Hearing>,
    pub(crate) change: Option<fields::Hearing>,
    /// The selection and caret `select` last saw.
    pub(crate) selection: ((usize, usize), usize),
    /// The last `caret` the mod passed, to move the caret as it changes.
    pub(crate) caret: Option<moonframe_core::Caret>,
}

/// A `ui.list` on screen: where it is scrolled, written as Rune lays it out.
pub(crate) struct Watched {
    pub(crate) drawn: bool,
    pub(crate) asked: Option<moonframe_core::ListScrollTo>,
    pub(crate) pending: Option<moonframe_core::ListScroll>,
    anchor: Option<moonframe_core::ListAnchor>,
    pub(crate) owner: String,
    pub(crate) id: String,
    pub(crate) row_height: moonframe_core::RowHeights,
    pub(crate) count: usize,
    pub(crate) window: ListWindow,
    pub(crate) padding_top: f32,
    pub(crate) seen: Rc<Cell<rune::ScrollPos>>,
}

/// Everything the window keeps. Rune hands views `&Ui`, so what a view has to
/// record while it draws sits in cells.
pub struct Ui {
    /// The workspace and what every window shares; see `windows`.
    pub(crate) shared: Rc<windows::Shared>,
    window_agent: Option<WindowAgent>,
    source_access: Option<devtools::Access>,
    /// The mod this window shows, in a window of its own; `None` in the
    /// main window, which shows the shell.
    pub(crate) shows: Option<String>,
    /// A mod's window: whether it is open, as far as it knows.
    pub(crate) opened: bool,
    /// A mod's window: the title bar it has, as its mod reads it.
    pub(crate) titlebar: Titlebar,
    /// The main window's: the windows mods open, by the mod each shows.
    pub(crate) mod_windows: windows::ModWindows,
    /// The workspace changed since the last poll: other windows draw it.
    pub(crate) touched: Cell<bool>,
    /// The poll is running: a change it makes is handed on as it ends.
    pub(crate) polling: Cell<bool>,
    /// The last change other windows made that this one has drawn.
    pub(crate) seen: Cell<u64>,
    pub(crate) dark: bool,
    pub(crate) fields: RefCell<HashMap<String, Field>>,
    pub(crate) lists: RefCell<HashMap<String, Watched>>,
    /// Pane sizes the user dragged to, by the pane's path.
    pub(crate) panes: HashMap<String, f32>,
    /// Which panes each split showed last, by the split's path: the frame
    /// one shows or hides lands at once.
    pub(crate) splits_shown: RefCell<HashMap<String, Vec<usize>>>,
    /// The same providers the GPUI app runs, started once Rune has a waker.
    provider_options: Option<moonframe_providers::ProviderOptions>,
    #[cfg(feature = "desktop")]
    desktop: Option<moonframe_providers::desktop::DesktopSession>,
    providers: Option<Providers>,
    events: Option<Receiver<Event>>,
    pending_event: Option<Event>,
    links: BTreeMap<String, Data>,
    /// How each provider's run stands: `app.providers`.
    run_states: BTreeMap<String, Data>,
    /// Decodes `ui.image`'s pictures; set once Rune has a waker.
    pub(crate) images: Option<ImageCache>,
    pub(crate) pictures: RefCell<HashMap<PathBuf, rune::Image>>,
    /// Where the user's choice of appearance is kept.
    pub(crate) settings: Option<PathBuf>,
    /// Draw the component browser instead of the app (`MOONFRAME_RUNE_GALLERY`).
    pub(crate) gallery: bool,
    /// Draw only the chosen component's preview, for a screenshot
    /// (`MOONFRAME_RUNE_PREVIEW_ONLY`), as GPUI's `--preview-only`.
    pub(crate) preview_only: bool,
    /// The native providers this build has, until they start.
    pub(crate) natives: Natives,
    /// The app's own `ui.view`s, by name.
    pub(crate) views: HashMap<String, View>,
    /// The component the browser shows.
    pub(crate) preview: Option<String>,
    pub(crate) terminals: terminal::Terminals,
    pub(crate) row_regions: render::RowRegions,
    /// How many matches each searched document last told its mod of.
    pub(crate) markdown_found: RefCell<HashMap<String, usize>>,
    /// What documents have to tell their mods, which a view cannot send.
    pub(crate) markdown_notes: RefCell<Vec<(String, String, Data)>>,
    /// What scrolling stacks ask of their ends, and tell of them.
    pub(crate) stack_ends: render::StackEnds,
    /// When `app:open` last opened pages, to keep it to a burst.
    pub(crate) opens: opens::Opens,
    /// What a drag inside the app carries, and the rows that take it.
    pub(crate) carrying: RefCell<Option<render::Carrying>>,
    pub(crate) carry_targets: RefCell<Vec<render::Target>>,
    /// Each document that follows its structure, by its place.
    pub(crate) documents: RefCell<HashMap<String, render::Document>>,
    /// Documents to scroll, each to a place in its text, next frame: gliding
    /// there, or at once when it follows another scroll (`scroll_at`).
    pub(crate) markdown_reveals: RefCell<Vec<(String, f32, bool)>>,
    /// A document's `scroll_at` waits for its new text to be laid out.
    pub(crate) markdown_again: Cell<bool>,
    pub(crate) inspecting: inspect::Inspecting,
    /// What each element is, while picking, by its key.
    pub(crate) crumbs: RefCell<HashMap<String, inspect::Crumb>>,
    pub(crate) browsers: browser::Browsers,
    pub(crate) videos: video::Videos,
    pub(crate) map_tiles: map::Tiles,
    /// The menus last put in the menu bar.
    pub(crate) shown_menus: Option<Vec<moonframe_core::AppMenu>>,
    pub(crate) app: Option<AppHandle<Ui>>,
    /// The app's icon, for its About panel.
    pub(crate) icon: Option<PathBuf>,
    /// The system's own About has left the app menu.
    about_replaced: bool,
    /// Open overlays and popovers, lowest first, as last drawn.
    pub(crate) layers: RefCell<Vec<keys::Layer>>,
    watching: Option<watch::Watching>,
    pub(crate) entries: entries::EntryWatch,
    window_states: window_state::WindowStates,
    /// How long a capture still waits for shells to answer.
    settle: Option<Duration>,
    /// A terminal cell's width in points, once the probe has been laid out.
    pub(crate) cell_width: Cell<Option<f32>>,
    /// Wakes the window from other threads; set once Rune has one.
    pub(crate) waker: Option<Waker>,
    /// Last folder-icon version this window drew with.
    icons_version: Cell<u64>,
    /// The elements a view asked for that only GPUI draws, by `ui.` name.
    pub(crate) left_out: RefCell<BTreeSet<String>>,
}

impl Drop for Ui {
    fn drop(&mut self) {
        if let Some(providers) = &mut self.providers {
            providers.shutdown();
        }
    }
}

impl Ui {
    /// Makes the window light, dark or follow the system, and keeps the
    /// choice for the next run, as the GPUI app does.
    pub(crate) fn set_appearance(&mut self, appearance: Appearance) {
        self.show_appearance(appearance);
        if let Some(path) = &self.settings
            && let Err(problem) = settings::save(path, &[(settings::APPEARANCE, appearance.name())])
        {
            tracing::warn!("cannot save the appearance: {problem}");
        }
    }

    /// `appearance`, as it was saved or just chosen.
    pub(crate) fn show_appearance(&mut self, appearance: Appearance) {
        self.shared.appearance.set(appearance);
        self.dark = appearance.is_dark(self.shared.system_dark.get());
        let mut workspace = self.workspace_mut();
        workspace.set_dark(self.dark);
        workspace.set_appearance(appearance, BTreeMap::new());
    }

    /// Does what a mod asked of the app; true when the view has to run.
    fn request(&mut self, from: &str, request: Request, tx: &mut Tx) -> bool {
        match request {
            #[cfg(feature = "desktop")]
            Request::Desktop(request) => self.desktop_request(from, request),
            #[cfg(not(feature = "desktop"))]
            Request::Desktop(_) => false,
            Request::Devtools(request) => self.source_request(from, request),
            Request::Command(command) => {
                match command {
                    Command::Inspect => self.inspect_for(from),
                    Command::InspectLayout => self.inspect_layout_for(from),
                    _ => self.act(APP, &Action::Command(command), tx),
                }
                true
            },
            Request::Open(url) => {
                if !self.opens.may_open(Instant::now()) {
                    tracing::warn!("{from}: `app:open` asked too often; a page was not opened");
                } else if let Err(problem) = tx.open_url(&url) {
                    self.workspace_mut()
                        .refuse(from, Error::new(format!("{problem:?}")));
                }
                false
            },
            Request::Pick(pick) => {
                self.pick(from, pick, tx);
                false
            },
            // Rune picks no blocks yet: the mod hears that none was taken.
            Request::PickBlock(request) => {
                self.workspace_mut().send(from, from, request.answer(None));
                true
            },
            // Rune's text is not selectable yet: only what mods draw.
            Request::Text(request) => {
                let mut workspace = self.workspace_mut();
                let text = request
                    .of
                    .as_ref()
                    .and_then(|of| workspace.drawn_text_for(from, of));
                workspace.send(from, from, request.answer(text, None));
                true
            },
            Request::WindowState(request) => {
                let waker = self.waker.clone();
                let changed = {
                    let mut workspace = self.shared.workspace_mut();
                    self.window_states.ask(&mut workspace, from, request, waker)
                };
                if changed {
                    self.touched.set(true);
                }
                changed
            },
            Request::WindowRestore(request) => {
                if from.split('/').next() != Some(moonframe_core::SHELL) {
                    self.shared.workspace_mut().refuse(
                        from,
                        Error::new(
                            "`app:window-restore`: only the shell may change what a mod keeps",
                        ),
                    );
                    return false;
                }
                self.workspace_mut()
                    .restore_window(&request.of, &request.id, request.state);
                true
            },
            Request::Appearance(appearance) => {
                self.set_appearance(appearance);
                true
            },
            Request::Edit(edit) => {
                self.edit_where_drawn(from, edit);
                true
            },
            // A preview opens nothing, as on GPUI.
            Request::Window(_) if from.starts_with(DEMO) => false,
            Request::Window(WindowRequest::Open {
                name,
                place,
                closed,
                ..
            }) => {
                if closed.is_some() {
                    self.workspace_mut().refuse(
                        from,
                        Error::new("`app:window`: `closed` is heard on GPUI only"),
                    );
                }
                self.show_mod_window(from, &name, place);
                true
            },
            Request::Window(WindowRequest::Scratch(_)) => {
                self.workspace_mut().refuse(
                    from,
                    Error::new("`app:window`: a folder in a scratch window opens on GPUI only"),
                );
                false
            },
            Request::Window(WindowRequest::Pane(pane)) => {
                self.workspace_mut().refuse_window_pane(
                    from,
                    &pane,
                    Error::new("`app:window`: a mounted copy opens in a window on GPUI only"),
                );
                true
            },
            Request::Window(WindowRequest::ClosePane(_)) => false,
            Request::Window(WindowRequest::Close(name)) => {
                self.close_mod_window(&name);
                true
            },
            other => {
                tracing::debug!("not on the Rune backend yet: {other:?} from {from}");
                false
            },
        }
    }

    /// Opens the panel `app:pick` asks for; Rune's return one path.
    fn pick(&self, from: &str, pick: Pick, tx: &mut Tx) {
        let mut options = FileDialogOptions {
            title: pick.prompt.clone().unwrap_or_default(),
            file_name: pick.name.clone(),
            directory: pick.folder.clone().map(PathBuf::from),
            ..FileDialogOptions::default()
        };
        if !pick.types.is_empty() {
            let types: Vec<&str> = pick.types.iter().map(String::as_str).collect();
            options = options.filter("Files", &types);
        }
        let owner = from.to_owned();
        let kind = pick.kind;
        let answer = move |ui: &mut Ui, picked: rune::FileDialogResult, _: &mut Tx| {
            let picked = picked.ok().flatten().map(|path| vec![path]);
            if kind == PickKind::Save
                && let Some(paths) = &picked
            {
                for path in paths {
                    moonframe_providers::grant_save(&owner, path);
                }
            }
            let answer = pick.answer(picked);
            ui.send(&owner, &owner, answer);
        };
        match kind {
            PickKind::Open => tx.open_file(options, answer),
            PickKind::Folder => tx.open_folder(options, answer),
            PickKind::Save => tx.save_file(options, answer),
        }
    }

    /// Runs what a control asks for, as `MoonframeApp::dispatch` does.
    pub(crate) fn act(&mut self, from: &str, action: &Action, tx: &mut Tx) {
        self.act_as(from, action, false, tx);
    }

    pub(crate) fn act_as(&mut self, from: &str, action: &Action, pressed: bool, tx: &mut Tx) {
        self.shared.acted();
        if let Action::Browser { to, id, command } = action {
            self.browser_command(to.as_deref().unwrap_or(from), id, *command, tx);
            return;
        }
        if let Action::Window(name) = action {
            if !from.starts_with(DEMO) && !self.hand_to_main(from, action) {
                self.show_mod_window(from, name, None);
            }
            return;
        }
        // Bound first: an arm may change the workspace again.
        let command = if pressed {
            self.workspace_mut().dispatch_press(from, action)
        } else {
            self.workspace_mut().dispatch(from, action)
        };
        self.forward_ready();
        match command {
            // The rest go to the main window, which keeps the menus and the
            // appearance; a mod's window closes, hides and zooms itself.
            Some(command)
                if !windows::window_command(command)
                    && self.hand_to_main(from, &Action::Command(command)) => {},
            Some(Command::Quit) => tx.quit(),
            Some(Command::Relaunch) => match moonframe_packages::relaunch::after_exit() {
                Ok(()) => tx.quit(),
                Err(problem) => tracing::error!("cannot start the app again: {problem}"),
            },
            Some(Command::Inspect) => self.inspect_for(from),
            Some(Command::InspectLayout) => self.inspect_layout_for(from),
            Some(Command::CloseWindow) => tx.close_window(),
            Some(Command::Minimize) => tx.minimize(),
            Some(Command::Maximize) => tx.toggle_maximized(),
            Some(Command::Reload) => {
                self.workspace_mut().reload();
                icons::reload_app_folders(self.workspace().roots().clone(), self.icon_wakers());
                self.shared.loaded.set(true);
            },
            // The other of light and dark, whatever the system is.
            Some(Command::ToggleTheme) => self.set_appearance(if self.dark {
                Appearance::Light
            } else {
                Appearance::Dark
            }),
            Some(other) => tracing::debug!("not on the Rune backend yet: {other:?}"),
            None => {},
        }
    }

    /// Delivers a control's message to the mod `to`.
    pub(crate) fn send(&mut self, from: &str, to: &str, msg: Data) {
        self.workspace_mut().send(from, to, msg);
        self.forward_ready();
    }

    // Rune polls before running input handlers. Start work on already
    // running providers during the handler so it can overlap this frame.
    // Defer the entire batch if starting a provider is necessary. A mod
    // window has no providers and still leaves its batch to the main one.
    fn forward_ready(&mut self) {
        if self.polling.get() {
            return;
        }
        let Some(providers) = &self.providers else {
            return;
        };
        let ready = {
            let workspace = self.workspace();
            workspace.has_outgoing()
                && workspace
                    .outbox_targets()
                    .all(|name| providers.running(name))
        };
        if ready {
            self.send_outbox();
        }
    }

    /// Opens the mod `name` in its window, as `from` asked, or says why not.
    fn show_mod_window(&mut self, from: &str, name: &str, place: Option<WindowPlace>) {
        if self.workspace().slot(name).is_none() {
            self.workspace_mut().refuse(
                from,
                Error::new(format!("`app:window`: no mod named `{name}`")),
            );
        } else if !self.open_mod_window(name, place) {
            tracing::warn!("`{name}` showed after launch: its window opens on the next one");
        }
    }

    /// Starts what views now want, and passes on what mods sent providers.
    fn flush_outbox(&mut self) {
        let wanted = self.workspace().wanted_providers();
        if let Some(providers) = &mut self.providers {
            providers.want(wanted);
        }
        self.send_outbox();
    }

    fn send_outbox(&mut self) {
        let Some(providers) = &mut self.providers else {
            return;
        };
        // A drain, which other windows need not draw.
        let outbox = self.shared.workspace_mut().take_causal_outbox();
        let refused: Vec<_> = outbox
            .filter_map(|(provider, sender, message, cause)| {
                let problem = providers
                    .send_causal(&provider, &sender, None, message, cause)
                    .err()?;
                Some((provider, problem))
            })
            .collect();
        for (provider, problem) in refused {
            self.workspace_mut().refuse(&provider, problem);
        }
    }

    /// Asks mods for the rows of each list that have scrolled into view.
    fn refill_lists(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for (key, list) in self.lists.borrow_mut().iter_mut() {
            let position = list.seen.get();
            let (offset, height) = (position.offset[1], position.viewport[1]);
            if height <= 0. {
                continue;
            }
            // Act once, after layout provides a viewport. Refill the destination
            // in this poll so jumping beyond the built rows does not flash blank.
            let mut destination = offset;
            let mut count = list.count;
            if let Some(request) = list.pending.take() {
                destination = request
                    .offset(
                        offset,
                        height,
                        list.padding_top,
                        &list.row_height,
                        list.count,
                    )
                    .min(position.max[1]);
            } else if let Some(anchor) = list.anchor.take()
                && let Some((shift, new_count)) = list.prepend_shift(&self.workspace(), &anchor)
            {
                // The old maximum excludes the new rows. Rune clamps this
                // offset against the replacement layout in this frame.
                destination += shift;
                count = new_count;
            }
            if (destination - offset).abs() > 0.5 {
                tx.scroll_to_instant(key.clone(), 0., destination);
                changed = true;
            }
            // Rune measures from the scroll container, row geometry from row zero.
            let shown = list
                .row_height
                .shown(destination - list.padding_top, height, count);
            let built = list.window.start..list.window.start + list.window.len;
            moonframe_core::perf::list(
                "rune",
                &list.owner,
                &list.id,
                count,
                height,
                &shown,
                &built,
            );
            if shown.start.saturating_sub(REFILL_MARGIN) < built.start
                || shown.end.saturating_add(REFILL_MARGIN).min(count) > built.end
            {
                let start = shown.start.saturating_sub(OVERSCAN);
                let window = ListWindow {
                    start,
                    len: (shown.len() + 2 * OVERSCAN).min(count - start),
                };
                changed |=
                    self.shared
                        .workspace_mut()
                        .set_list_window(&list.owner, &list.id, window);
            }
        }
        self.touched.set(self.touched.get() || changed);
        changed
    }
}

/// `AppSpec` wants a plain `fn`; `App::init` hands it the real one.
fn unused_init() -> Ui {
    Ui::open(PathBuf::new(), None)
}

/// What [`COMPILED`] tells Luau.
fn compiled() -> BTreeMap<String, bool> {
    COMPILED
        .iter()
        .map(|(name, on)| ((*name).to_owned(), *on))
        .collect()
}

impl Ui {
    fn open(roots: impl Into<Roots>, store: Option<Box<dyn Persist>>) -> Self {
        moonframe_core::perf::startup::mark("rune_ui_open_start");
        let mut workspace = Workspace::open_for_window(roots, true, store, compiled());
        moonframe_core::perf::startup::mark("rune_icons_start");
        icons::load_app_folders(workspace.roots());
        moonframe_core::perf::startup::mark("rune_icons_done");
        workspace.set_host("renderer", Data::from("rune"));
        // Rune's default window has macOS's buttons over its content, and a
        // native frame elsewhere: a view has to leave them room only there.
        let gallery = std::env::var_os("MOONFRAME_RUNE_GALLERY").is_some();
        workspace.show_demos(gallery);
        let platform = Platform::current();
        workspace.set_window(WindowState {
            titlebar: match platform {
                Platform::Macos => workspace.chrome().titlebar,
                Platform::Linux | Platform::Windows => Titlebar::System,
            },
            ..WindowState::default()
        });
        let mut ui = Self::new(Rc::new(windows::Shared::new(workspace)), None);
        ui.gallery = gallery;
        ui.preview_only = std::env::var_os("MOONFRAME_RUNE_PREVIEW_ONLY").is_some();
        ui.natives = natives::natives();
        ui.preview = std::env::var("MOONFRAME_RUNE_GALLERY")
            .ok()
            .filter(|name| !name.is_empty() && name != "1");
        moonframe_core::perf::startup::mark("rune_ui_open_done");
        ui
    }

    /// A window's own state, drawing from `shared`: the main window's
    /// (`shows` is `None`), or the window of the mod `shows`.
    fn new(shared: Rc<windows::Shared>, shows: Option<String>) -> Self {
        Self {
            shared,
            window_agent: None,
            source_access: None,
            shows,
            opened: false,
            titlebar: Titlebar::System,
            mod_windows: windows::ModWindows::new(),
            touched: Cell::new(false),
            polling: Cell::new(false),
            seen: Cell::new(0),
            dark: true,
            fields: RefCell::default(),
            lists: RefCell::default(),
            panes: HashMap::new(),
            splits_shown: RefCell::default(),
            provider_options: None,
            #[cfg(feature = "desktop")]
            desktop: None,
            providers: None,
            events: None,
            pending_event: None,
            links: BTreeMap::new(),
            run_states: BTreeMap::new(),
            images: None,
            pictures: RefCell::default(),
            gallery: false,
            preview_only: false,
            settings: None,
            natives: Natives::default(),
            views: HashMap::new(),
            preview: None,
            terminals: terminal::Terminals::default(),
            row_regions: render::RowRegions::default(),
            markdown_found: RefCell::default(),
            markdown_notes: RefCell::default(),
            stack_ends: render::StackEnds::default(),
            opens: opens::Opens::default(),
            documents: RefCell::default(),
            markdown_again: Cell::default(),
            carrying: RefCell::default(),
            carry_targets: RefCell::default(),
            markdown_reveals: RefCell::default(),
            inspecting: inspect::Inspecting::default(),
            crumbs: RefCell::default(),
            browsers: browser::Browsers::default(),
            videos: video::Videos::default(),
            map_tiles: map::Tiles::default(),
            shown_menus: None,
            app: None,
            icon: None,
            about_replaced: false,
            layers: RefCell::default(),
            watching: None,
            entries: entries::EntryWatch::default(),
            window_states: window_state::WindowStates::default(),
            settle: None,
            cell_width: Cell::new(None),
            waker: None,
            icons_version: Cell::new(icons::version()),
            left_out: RefCell::default(),
        }
    }

    /// Wakers for every window so a background icon reload wakes all of them.
    pub(crate) fn icon_wakers(&self) -> Vec<Waker> {
        let wakers = self.shared.wakers();
        if !wakers.is_empty() {
            return wakers;
        }
        self.waker.clone().into_iter().collect()
    }
}

fn provider_events(provider_wake: Waker) -> (Events, Receiver<Event>) {
    let (sender, events) = channel();
    let notify = move |event: Event| {
        // The send moves the name. Keep a copy only for traced notifications.
        let name = match &event {
            Event::Newest { provider, .. } => {
                tracing::event_enabled!(target: "moonframe::interaction", tracing::Level::TRACE)
                    .then(|| provider.clone())
            },
            _ => None,
        };
        if sender.send(event).is_ok() {
            if let Some(provider) = name {
                tracing::trace!(target: "moonframe::interaction",
                    at_us=%moonframe_core::perf::unix_micros(), renderer="rune",
                    stage="wake_request", provider=%provider.escape_debug());
            }
            provider_wake();
        }
    };
    (Arc::new(notify), events)
}

/// As for the GPUI `capture` feature: a headless `--snap` runs on a virtual
/// clock, so it waits for what providers and shells take real time to say.
fn capture_delay() -> Option<Duration> {
    let delay = std::env::var("MOONFRAME_CAPTURE_DELAY").ok()?;
    Some(Duration::from_millis(delay.parse().ok()?))
}

fn view(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    static FIRST_VIEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ui.is_main() {
        moonframe_core::perf::startup::mark_once(&FIRST_VIEW, "rune_first_view_start");
        moonframe_core::perf::mark("build", "rune");
        ui.shared.system_dark.set(cx.system_dark());
    }
    let began = Instant::now();
    let window = render::window(ui);
    ui.stack_ends.drawn();
    ui.lists
        .borrow_mut()
        .retain(|_, list| std::mem::take(&mut list.drawn));
    if let Some(name) = &ui.shows {
        ui.shared.drew(name, began.elapsed());
    } else {
        moonframe_core::perf::mark("built", "rune");
        moonframe_core::perf::startup::first_view("rune_first_view_done", || ui.workspace());
    }
    window
}

/// Each frame's housekeeping: the system's appearance, what providers said
/// and were sent, lists to refill, and what mods asked of a host this backend
/// does not have yet.
fn poll(ui: &mut Ui, _: f64, tx: &mut Tx) -> bool {
    static FIRST_POLL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static FIRST_POLL_DONE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if ui.is_main() {
        moonframe_core::perf::startup::mark_once(&FIRST_POLL, "rune_first_poll_start");
        tracing::trace!(target: "moonframe::interaction",
            at_us=%moonframe_core::perf::unix_micros(), renderer="rune", stage="poll_entry");
    }
    ui.polling.set(true);
    let changed = polled(ui, tx);
    ui.polling.set(false);
    if ui.is_main() {
        moonframe_core::perf::startup::mark_once(&FIRST_POLL_DONE, "rune_first_poll_done");
    }
    changed
}

/// The poll's work; see [`poll`].
fn polled(ui: &mut Ui, tx: &mut Tx) -> bool {
    let prior = ui.touched.take();
    let local = prior && ui.is_main() && {
        let workspace = ui.workspace();
        !workspace.stylesheet().animations_enabled() && !workspace.has_outgoing()
    };
    let mut changed = false;
    // The first frames started what the view shows: let it answer, once.
    if (!ui.terminals.views.get_mut().is_empty() || ui.map_tiles.fetching())
        && let Some(delay) = ui.settle.take()
    {
        std::thread::sleep(delay);
    }
    // Only `system` follows the system: a choice of light or dark stands.
    let dark = ui
        .shared
        .appearance
        .get()
        .is_dark(ui.shared.system_dark.get());
    if dark != ui.dark {
        ui.dark = dark;
        if ui.is_main() {
            ui.workspace_mut().set_dark(dark);
        }
        changed = true;
    }
    // What mods read of the system whatever the window is, as it changes:
    // the workspace is every window's, so only a change wakes the others.
    let system = ui.shared.system_dark.get();
    if ui.is_main() && ui.workspace().system_dark() != Some(system) {
        ui.workspace_mut().set_system_dark(system);
        changed = true;
    }
    changed |= ui.reload_changed();
    if ui.is_main() {
        changed |= ui.reconcile_entries();
    }
    icons::attach_startup_waker(ui.waker.as_ref());
    let icons_version = icons::version();
    if ui.icons_version.replace(icons_version) != icons_version {
        changed = true;
        if ui.is_main() {
            ui.changed_workspace();
        }
    }
    changed |= ui.settle_browsers();
    changed |= ui.tell_selections();
    for (document, y, at_once) in ui.markdown_reveals.take() {
        if at_once {
            tx.scroll_to_instant(document, 0., y);
        } else {
            tx.scroll_to(document, 0., y);
        }
        changed = true;
    }
    changed |= ui.markdown_again.take();
    for (owner, to, note) in ui.markdown_notes.take() {
        ui.send(&owner, &to, note);
        changed = true;
    }
    for (owner, to, note) in ui.stack_ends.settle(tx) {
        ui.send(&owner, &to, note);
        changed = true;
    }
    if let Some(cache) = &ui.images {
        changed |= ui.map_tiles.take_ready(cache);
    }
    // A failed tile comes up for another try: the view asks for what shows.
    let now = Instant::now();
    changed |= ui.map_tiles.retry_due(now);
    if let Some(due) = ui.map_tiles.next_retry() {
        tx.wake_after(due.saturating_duration_since(now));
    }
    ui.settle_maps(tx);
    ui.videos.retire();
    // The main window keeps the menus and the providers.
    if ui.is_main() {
        ui.sync_menus();
        if ui.app.is_some() && !ui.about_replaced {
            ui.about_replaced = menus::drop_system_about();
        }
        changed |= ui.take_events();
        if ui.window_states.take_ready(&mut ui.shared.workspace_mut()) {
            ui.touched.set(true);
            changed = true;
        }
        if ui.pending_event.is_some() {
            tx.wake_after(Duration::ZERO);
        }
    }
    changed |= ui.terminal_changed();
    // What a shell said before it ended reaches its tab before the tab
    // closes for the exit, as on GPUI.
    changed |= ui.tell_shell_events();
    ui.tell_exits();
    ui.settle_pick(tx);
    ui.tell_blurs();
    changed |= ui.refill_lists(tx);
    // And does what mods ask of providers and the app, whichever window
    // they were drawn in.
    if ui.is_main() {
        ui.flush_outbox();
        // Bound first: a request may change the workspace again.
        let mut requests = ui.shared.workspace_mut().take_requests();
        // Every start runs `init` again: a relaunch it asked, or a message
        // it sent asked, would never stop (as in GPUI's `forward`). What was
        // asked before a reload this poll made is the user's, and goes.
        let before: Vec<_> = ui.shared.before_load.borrow_mut().drain(..).collect();
        if ui.shared.loaded.take() {
            requests.retain(|(asker, request)| {
                let relaunch = matches!(request, Request::Command(Command::Relaunch));
                if relaunch {
                    tracing::warn!("{asker}: a relaunch asked for as the app loads is ignored");
                }
                !relaunch
            });
        }
        for (sender, request) in before.into_iter().chain(requests) {
            changed |= ui.request(&sender, request, tx);
        }
    }
    // What a handler since the last poll, or this poll, changed in the
    // workspace, the other windows draw too.
    let during = ui.touched.take();
    if prior || during {
        // An instant handler already woke this poll. Keep its redraw and
        // notify peers, but avoid asking for another poll just like it.
        if local && !during && !changed && !ui.workspace().has_outgoing() {
            ui.notify_mod_windows();
        } else {
            ui.changed_workspace();
        }
        changed = true;
    }
    changed | ui.others_changed()
}

/// A key no control took.
fn on_key(ui: &mut Ui, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
    ui.key(event, tx)
}
