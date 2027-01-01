//! The Plugins window's place in the app: opening it, and laying the app
//! over again once a plugin came, went, or was turned on or off.

use {
    super::*, crate::packages::plugins::Loaded, moonframe_core::ReadAhead,
    moonframe_providers::Discovery,
};

#[cfg(feature = "updates")]
pub(super) mod updates;

#[cfg(feature = "mcp-servers")]
pub(super) mod configuration_set;
mod welcome;

pub(crate) use welcome::welcome;

/// The window that holds the plugins: their own, or the app's Settings.
#[cfg(not(feature = "connections"))]
pub(super) type Opened = WindowHandle<component::Root>;
#[cfg(feature = "connections")]
pub(super) type Opened = crate::settings_window::Opened;

/// The menu's Plugins… and, where something can be connected, Settings….
pub(super) fn on_actions(cx: &mut App) {
    #[cfg(feature = "mcp-servers")]
    cx.on_action(|_: &InstallConfigurationSet, cx| {
        if let Some(app) = hub::front(cx) {
            app.update(cx, configuration_set::choose);
        }
    });
    #[cfg(feature = "mcp-servers")]
    cx.on_action(|_: &InstallConfigurationUrl, cx| {
        if let Some(app) = hub::front(cx) {
            let url = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default();
            app.update(cx, |app, cx| configuration_set::from_url(app, url, cx));
        }
    });
    cx.on_action(|_: &ShowPlugins, cx| {
        if let Some(app) = hub::front(cx) {
            app.update(cx, MoonframeApp::show_plugins);
        }
    });
    #[cfg(feature = "connections")]
    cx.on_action(|_: &ShowSettings, cx| {
        use crate::settings_window::Page;
        if let Some(app) = hub::front(cx) {
            app.update(cx, |app, cx| {
                let pages = app.settings_pages();
                let first = pages
                    .iter()
                    .find(|page| !crate::settings_window::is_embedded(&page.name))
                    .or_else(|| pages.first());
                let page = match first {
                    Some(first) => Page::App(first.name.clone()),
                    // Its key works in every app; one with nothing connected
                    // and no page of its own has none.
                    None if moonframe_connections::shared().is_empty() => return,
                    None => Page::Connections,
                };
                app.show_settings(page, cx);
            });
        }
    });
}

impl MoonframeApp {
    /// Opens the app's Plugins window, or raises it, whichever main window
    /// it was opened from. A sealed app keeps what it was built with.
    pub(crate) fn show_plugins(&mut self, cx: &mut Context<Self>) {
        if cfg!(feature = "sealed") {
            return;
        }
        if crate::plugins_page::open_in_host(None, cx) {
            return;
        }
        self.show_plugins_in(packages::plugins::list_file(), cx);
    }

    /// [`Self::show_plugins`], on the plugins in `list` if one is named.
    #[cfg(feature = "connections")]
    pub(crate) fn show_plugins_in(&mut self, list: Option<PathBuf>, cx: &mut Context<Self>) {
        self.show_settings_with(crate::settings_window::Page::Plugins, list, cx);
    }

    /// [`Self::show_plugins`], on the plugins in `list` if one is named.
    #[cfg(not(feature = "connections"))]
    pub(crate) fn show_plugins_in(&mut self, list: Option<PathBuf>, cx: &mut Context<Self>) {
        let (hub, folders, app) = (self.hub.clone(), self.folders.clone(), cx.entity());
        // After this update, as for the component browser.
        windows::after_opening(cx, move |cx| {
            let open = (hub.read(cx).plugins).filter(|plugins| windows::is_open(*plugins, cx));
            match open {
                Some(plugins) => {
                    let _ = plugins.update(cx, |_, window, _| window.activate_window());
                },
                None => crate::plugins_window::PluginsWindow::open(
                    Some(app),
                    folders,
                    list,
                    move |plugins, cx| hub.update(cx, |hub, _| hub.plugins = plugins),
                    cx,
                ),
            }
        });
    }
}

#[cfg(not(feature = "connections"))]
impl MoonframeApp {
    /// The window that shows plugins' settings, while it is open.
    pub(crate) fn settings_open(&self, cx: &App) -> Option<WindowId> {
        let open = self.hub.read(cx).plugins?;
        windows::is_open(open, cx).then(|| open.window_id())
    }
}

impl MoonframeApp {
    /// The folders it was opened from.
    pub(crate) fn folders(&self) -> &Folders {
        &self.folders
    }

    /// The mod that draws the settings of the installed plugin in `folder`:
    /// its own, of the `settings` region.
    pub(crate) fn plugin_settings(&self, folder: &Path) -> Option<&str> {
        let workspace = &self.workspace;
        (workspace.region("settings").into_iter())
            .find(|name| workspace.package_of(name) == Some(folder))
    }

    /// Whether the mod `name` draws the settings of an installed plugin.
    fn is_plugin_settings(&self, name: &str) -> bool {
        !cfg!(feature = "sealed")
            && self.workspace.region("settings").contains(&name)
            && self.workspace.package_of(name).is_some()
    }

    /// Has the app show the settings the plugin's mod `name` draws in its own
    /// Settings; false when they are no plugin's, or it has no place for them.
    pub(super) fn open_settings_in_host(&self, name: &str, cx: &mut App) -> bool {
        self.is_plugin_settings(name) && crate::plugins_page::open_in_host(Some(name), cx)
    }

    /// Whether the installed plugin in `folder` gives agents tools now.
    pub(crate) fn plugin_gives_tools(&self, folder: &Path) -> bool {
        self.workspace.gives_agents_tools(folder)
    }

    /// Whether the app itself ships a settings mod named `name`.
    pub(crate) fn has_settings_page(&self, name: &str) -> bool {
        self.workspace.region("settings").contains(&name) && self.workspace.shipped_module(name)
    }
}

#[cfg(feature = "connections")]
impl MoonframeApp {
    /// The page of Settings the mod `name` draws, if it is one.
    pub(crate) fn settings_page(&self, name: &str) -> Option<crate::settings_window::Page> {
        use crate::settings_window::Page;
        if self.settings_pages().iter().any(|page| page.name == name) {
            return Some(Page::App(name.to_owned().into()));
        }
        self.is_plugin_settings(name)
            .then(|| Page::PluginSettings(name.to_owned().into()))
    }

    /// The pages the app brings to Settings: its own mods of the `settings`
    /// region, in their order. A package's or the user's is never one.
    pub(crate) fn settings_pages(&self) -> Vec<crate::settings_window::AppPage> {
        let workspace = &self.workspace;
        (workspace.region("settings").into_iter())
            .filter(|name| workspace.shipped_module(name))
            .filter_map(|name| {
                let meta = workspace.slot(name)?.meta()?;
                let tab = meta.tab.as_ref();
                let title = (tab.and_then(|tab| tab.title.clone()))
                    .or_else(|| meta.title.clone())
                    .unwrap_or_else(|| name.to_owned());
                let icon = tab.and_then(|tab| tab.icon.as_ref());
                Some(crate::settings_window::AppPage {
                    name: name.to_owned().into(),
                    title: title.into(),
                    icon: icon.map_or_else(
                        || "icons/settings.svg".into(),
                        |icon| format!("icons/{}.svg", icon.name()).into(),
                    ),
                })
            })
            .collect()
    }

    /// The Settings window, while it is open and this app's pages are in it.
    pub(crate) fn settings_shown(
        &self,
        cx: &App,
    ) -> Option<(WindowId, Entity<crate::settings_window::SettingsWindow>)> {
        let (window, shown) = self.hub.read(cx).plugins.clone()?;
        let shown = shown.upgrade().filter(|_| windows::is_open(window, cx))?;
        let ours = shown.read(cx).main_window() == Some(self.main_window);
        ours.then(|| (window.window_id(), shown))
    }

    /// The Settings window, while it is open, whichever main window's.
    #[cfg(any(feature = "acp", feature = "chat"))]
    pub(crate) fn any_settings(&self, cx: &App) -> Option<WindowId> {
        let (window, _) = self.hub.read(cx).plugins.clone()?;
        windows::is_open(window, cx).then(|| window.window_id())
    }

    pub(crate) fn settings_open(&self, cx: &App) -> Option<WindowId> {
        self.settings_shown(cx).map(|(window, _)| window)
    }

    /// Opens the app's Settings at `page`, or raises them there.
    pub(crate) fn show_settings(
        &mut self,
        page: crate::settings_window::Page,
        cx: &mut Context<Self>,
    ) {
        use crate::settings_window::Page;
        if matches!(page, Page::Plugins) && crate::plugins_page::open_in_host(None, cx) {
            return;
        }
        self.show_settings_with(page, packages::plugins::list_file(), cx);
    }

    fn show_settings_with(
        &mut self,
        page: crate::settings_window::Page,
        list: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let (hub, folders, app) = (self.hub.clone(), self.folders.clone(), cx.entity());
        windows::after_opening(cx, move |cx| {
            let open = (hub.read(cx).plugins.clone())
                .filter(|(settings, _)| windows::is_open(*settings, cx));
            if let Some((settings, shown)) = open {
                let _ = settings.update(cx, |_, window, cx| {
                    let _ = shown.update(cx, |shown, cx| shown.show(page, window, cx));
                    window.activate_window();
                });
                return;
            }
            crate::settings_window::SettingsWindow::open(
                page,
                Some(app),
                moonframe_connections::shared().clone(),
                folders,
                list,
                move |settings, cx| hub.update(cx, |hub, _| hub.plugins = settings),
                cx,
            );
        });
    }
}

/// What the mod `name` calls itself, in whichever main window shows it.
#[cfg(feature = "connections")]
pub(crate) fn mod_title(name: &str, cx: &App) -> Option<String> {
    hub::every(cx)
        .into_iter()
        .find_map(|app| app.read(cx).mod_title(name))
}

/// The title of the chat whose window the mod `name` is, as `app.chat` has it:
/// what the user knows it by, where the window's own title is the agent's.
#[cfg(feature = "connections")]
pub(crate) fn chat_title(name: &str, cx: &App) -> Option<String> {
    use moonframe_core::Data;
    if !moonframe_core::chat_window(name) {
        return None;
    }
    let text = |data: &Data, key: &str| match data.get(key) {
        Some(Data::String(text)) => Some(text.to_string()),
        _ => None,
    };
    hub::every(cx).into_iter().find_map(|app| {
        let Some(Data::List(chats)) = app.read(cx).workspace.host_value("chat")?.get("chats")
        else {
            return None;
        };
        let chat = chats.iter().find(|chat| {
            text(chat, "owner").as_deref() == Some(SHELL)
                && text(chat, "cwd").is_some_and(|cwd| Path::new(&cwd).ends_with(name))
        })?;
        text(chat.get("view")?, "title").filter(|title| !title.trim().is_empty())
    })
}

/// Lays every main window over the layers in `folders`, once the installed
/// packages changed. An installed app watches no files, so the Plugins
/// window says when they did; `edited` says that files in one that stays did.
pub(crate) async fn packages_changed(folders: Folders, edited: bool, cx: &mut AsyncApp) {
    // What agents may load without a question is told by what loads here.
    #[cfg(any(feature = "acp", feature = "chat"))]
    {
        let folders = folders.clone();
        cx.background_executor()
            .spawn(async move { crate::agent_access::plugins::switched(&folders) })
            .await;
    }
    lay_again(folders, edited, None, cx).await;
}

/// How often files touched while they are read are read again.
const MAX_TRIES: usize = 5;

/// What the user agreed that an agent has the app load.
#[cfg_attr(not(any(feature = "acp", feature = "chat")), allow(dead_code))]
pub(crate) struct Agreed {
    pub(crate) own: PathBuf,
    pub(crate) shipped: Vec<PathBuf>,
    pub(crate) files: Loaded,
    /// The folders whose providers may start again.
    pub(crate) starts: Vec<PathBuf>,
}

impl Agreed {
    /// The files as they are, if that is as agreed.
    fn now(&self) -> Option<Loaded> {
        let now = Loaded::read(&self.own, &self.shipped).ok()?;
        now.same(&self.files).then_some(now)
    }

    /// Whether what was read `ahead` is what was agreed to, byte for byte.
    fn holds(&self, ahead: &Ahead) -> bool {
        // Windows opened from elsewhere are watched, and load as their files
        // are saved, whatever an agent asks.
        let holds = |roots: &Roots, path: &Path, text: Option<&[u8]>| {
            let mut entries = roots.external_entries().values();
            let alone = entries.any(|entry| entry.loads_from(path));
            self.files.holds(path, text, alone)
        };
        let windows = ahead
            .windows
            .iter()
            .all(|(_, files)| (files.texts()).all(|(path, text)| holds(files.roots(), path, text)));
        let found = &ahead.providers;
        windows && (found.texts()).all(|(path, text)| holds(found.roots(), path, Some(text)))
    }
}

/// [`packages_changed`], over the same layers too if a package was `edited`.
/// With what was `agreed`, nothing else is laid: where it is not what is
/// there, this lays nothing and is false.
async fn lay_again(
    folders: Folders,
    edited: bool,
    agreed: Option<Agreed>,
    cx: &mut AsyncApp,
) -> bool {
    let agreed = agreed.map(Arc::new);
    let mut tries = 0;
    loop {
        let Some(ahead) = cx.update(|cx| read_ahead(folders.clone(), cx)) else {
            return true;
        };
        let mut ahead = match &agreed {
            None => ahead.await,
            Some(agreed) => {
                let agreed = agreed.clone();
                let checked = cx.background_executor().spawn(async move {
                    let before = agreed.now()?;
                    let mut ahead = ahead.await;
                    let held = agreed.now()? == before && agreed.holds(&ahead);
                    ahead.providers.restart_only(agreed.starts.clone());
                    Some(held.then_some(ahead))
                });
                match checked.await {
                    None => return false,
                    Some(Some(ahead)) => ahead,
                    // Touched while they were read.
                    Some(None) => {
                        tries += 1;
                        if tries == MAX_TRIES {
                            return false;
                        }
                        continue;
                    },
                }
            },
        };
        ahead.edited = edited;
        // What a host allows, or a file, may have changed meanwhile.
        if cx.update(|cx| lay_over_read(ahead, cx)) {
            return true;
        }
    }
}

/// An agent, or an update, changed the plugins: an open Plugins window reads
/// them again.
pub(crate) struct ChangedElsewhere;

impl Global for ChangedElsewhere {}

/// Lays every window over the plugins an agent turned on or off, and reads
/// their files again if it `edited` one; false, with nothing laid, if what was
/// there is not what was `agreed`.
#[cfg(any(feature = "acp", feature = "chat"))]
pub(crate) async fn changed_by_agent(
    folders: Folders,
    edited: bool,
    agreed: Agreed,
    cx: &mut AsyncApp,
) -> bool {
    let laid = lay_again(folders, edited, Some(agreed), cx).await;
    // The list may have changed all the same.
    cx.update(|cx| cx.set_global(ChangedElsewhere));
    laid
}

#[cfg(any(feature = "acp", feature = "chat"))]
impl MoonframeApp {
    /// The folders the app's plugins are in, if its shell lets agents manage
    /// them. A sealed app has none.
    pub(crate) fn agent_plugins(&self) -> Option<Folders> {
        let may = !cfg!(feature = "sealed") && self.workspace.agents_manage_plugins();
        may.then(|| self.folders.clone())
    }

    /// The folders this window is laid over now.
    pub(crate) fn layer_folders(&self) -> Vec<PathBuf> {
        let layers = self.workspace.roots().layers();
        layers.map(Path::to_owned).collect()
    }

    /// What is wrong with the `parts` of a plugin, and with the app's styles
    /// and words, which every plugin adds to; and whether a provider of its is
    /// still starting, so more may come.
    pub(crate) fn problems_of(
        &self,
        parts: &packages::plugins::Parts,
        cx: &App,
    ) -> (Vec<String>, bool) {
        let of = |name: &str| name.split(['#', '/']).next().unwrap_or(name).to_owned();
        let mut problems: Vec<String> = (self.workspace.problems().into_iter())
            .filter(|(name, _)| {
                parts.mods.contains(&of(name))
                    || parts.components.iter().any(|one| one == name)
                    || ["style", "locales"].contains(name)
            })
            .map(|(name, problem)| format!("{name}: {problem}"))
            .collect();
        let hub = self.hub.read(cx);
        let mut starting = false;
        for name in &parts.providers {
            let state = hub.run_states.get(name);
            let field = |field: &str| match state.and_then(|state| state.get(field)) {
                Some(Data::String(text)) => Some(text.to_string()),
                _ => None,
            };
            match field("state").as_deref() {
                Some("starting" | "restarting") => starting = true,
                Some("stopped") => {
                    let why = field("why").unwrap_or_else(|| "stopped".to_owned());
                    let reason = field("reason").unwrap_or_default();
                    problems.push(format!("provider {name} {why}: {reason}"));
                },
                _ => {},
            }
        }
        (problems, starting)
    }
}

/// What the app's new layers hold, read off the main thread.
pub(crate) struct Ahead {
    windows: Vec<(WeakEntity<MoonframeApp>, ReadAhead)>,
    /// Every window shares the providers.
    providers: Discovery,
    /// Files changed in layers that stay: they load again all the same.
    edited: bool,
}

pub(crate) fn read_ahead(folders: Folders, cx: &mut App) -> Option<Task<Ahead>> {
    let apps = hub::every(cx);
    let layers = apps.first().and_then(|app| app.read(cx).layers.clone());
    let readers: Vec<_> = (apps.into_iter())
        .map(|app| {
            let this = app.read(cx);
            (
                app.downgrade(),
                this.layers.clone(),
                this.workspace.reader(),
            )
        })
        .collect();
    let hub = hub::hub_of(cx)?;
    let hub = hub.read(cx);
    let (entries, find) = (hub.entries().clone(), hub.providers.finder());
    Some(cx.background_spawn(async move {
        let base = folders.roots();
        let roots = |layers: Option<Roots>| entries.apply(layers.unwrap_or_else(|| base.clone()));
        Ahead {
            edited: false,
            providers: find(roots(layers)),
            windows: readers
                .into_iter()
                .map(|(app, layers, read)| (app, read(roots(layers))))
                .collect(),
        }
    }))
}

/// Lays the main windows and the providers over what was read for them;
/// false, with nothing changed, if any of it is out of date.
pub(crate) fn lay_over_read(ahead: Ahead, cx: &mut App) -> bool {
    let Some(hub) = hub::hub_of(cx) else {
        return true;
    };
    let shared = hub.read(cx);
    let allowed = |roots: &Roots| &shared.entry_roots(roots.clone()) == roots;
    let mut windows = Vec::new();
    for (app, files) in ahead.windows {
        // One may have closed.
        let Some(app) = app.upgrade() else {
            continue;
        };
        let workspace = &app.read(cx).workspace;
        if !allowed(files.roots()) {
            return false;
        }
        if ahead.edited || files.roots() != workspace.roots() {
            if !workspace.is_current(&files) {
                return false;
            }
            windows.push((app, files));
        }
    }
    if !allowed(ahead.providers.roots()) || !shared.providers.is_current(&ahead.providers) {
        return false;
    }
    for (app, files) in windows {
        let roots = files.roots().clone();
        app.update(cx, |app, cx| {
            app.lay(&roots, |workspace, _| workspace.set_roots_read(files), cx);
            #[cfg(any(feature = "acp", feature = "chat"))]
            app.sweep_agents();
        });
    }
    // Also for the tools a provider of a plugin's gives.
    moonframe_providers::mcp::changed();
    let (gone, shared) = hub.update(cx, |hub, _| {
        hub.reload_providers(|providers| providers.set_discovery(ahead.providers))
    });
    hub::deliver(shared, cx);
    for app in hub::every(cx) {
        app.update(cx, |app, cx| {
            for name in &gone {
                app.workspace.clear_host(name, None);
            }
            cx.notify();
        });
    }
    true
}
