//! [`Moonframe`]: how an app built on this library says who it is and what
//! it adds, then runs.

// keep-sorted start
pub(crate) mod agent;
mod entries;
mod options;
// keep-sorted end

pub use options::{AppOptions, OptionTakes, app_options};
pub(crate) use options::{first_word, take as take_options, this_run};

pub use entries::EmbeddedEntries;

use {
    crate::{
        Identity,
        hosted::{HostView, Registry, ViewInit},
    },
    gpui_kit::{AssetSource, Context, Window},
    moonframe_providers::{Native, Natives, window_agent::WindowAgent},
    std::{
        io,
        path::{Path, PathBuf},
        process::ExitCode,
        sync::Arc,
    },
};

/// An app on Moonframe: its name and its parts, then [`run`](Self::run).
///
/// Its layers are, lowest first: the toolbox (Moonframe's components,
/// providers and stylesheet, with none of the starter's mods unless it
/// [keeps](Self::keep) them), the packages the user installed, the app's
/// own folder, and the user's `~/.config/<name>` on top.
pub struct Moonframe {
    pub(crate) capture: Option<InitialCapture>,
    pub(crate) entries: moonframe_core::entries::Entries,
    pub(crate) view_diagnostics: Option<moonframe_core::ViewDiagnostics>,
    pub(crate) providers: moonframe_providers::ProviderOptions,
    /// Where `moonframe.view` calls reach the app's main windows.
    pub(crate) windows: crate::app::Windows,
    pub(crate) errors: Vec<String>,
    /// One instance at a time (see `crate::instance`).
    pub(crate) single_instance: bool,
    /// Only draw mods mounted in the shell, in open mod windows, or in regions.
    pub(crate) visible_mods_only: bool,
    /// The app's own command-line options, and what runs with them.
    pub(crate) options: Vec<(String, OptionTakes)>,
    pub(crate) on_options: Option<options::OnOptions>,
    pub(crate) identity: Identity,
    pub(crate) app: Option<AppSource>,
    pub(crate) assets: Option<Arc<dyn AssetSource>>,
    pub(crate) project: Option<PathBuf>,
    pub(crate) keep: Vec<String>,
    /// What agents changing the app are told and check it with.
    pub(crate) agent: AgentHints,
    pub(crate) natives: Natives,
    pub(crate) views: Registry,
    /// The mod whose menu bar item the main window hangs under; see [`Moonframe::panel`].
    pub(crate) panel: Option<String>,
    /// The shortcut that shows the main window; see [`Moonframe::launcher`].
    pub(crate) launcher: Option<String>,
    pub(crate) log: String,
    /// The app's own log layers, from [`Moonframe::log_layer`].
    pub(crate) log_layers: Vec<LogLayer>,
    /// The app's own tokio runtime, from [`Moonframe::tokio`].
    #[cfg(feature = "tokio")]
    pub(crate) runtime: Option<moonframe_providers::tokio::runtime::Handle>,
    /// The app's own speech engines, from [`Moonframe::speech_engine`].
    #[cfg(feature = "speech")]
    pub(crate) speech_engines: Vec<moonframe_speech::HostEngine>,
}

/// A layer an app adds to the log; see [`Moonframe::log_layer`].
pub type LogLayer =
    Box<dyn tracing_subscriber::Layer<tracing_subscriber::Registry> + Send + Sync + 'static>;

/// What a host says to agents changing its app, from
/// [`Moonframe::agent_guide`] and [`Moonframe::agent_check`].
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentHints {
    pub(crate) guide: Option<String>,
    pub(crate) check: Option<String>,
}

/// Where the host's own app folder comes from.
#[derive(Clone)]
pub(crate) enum AppSource {
    /// A folder on disk: the app's sources while it is developed.
    Dir(PathBuf),
    /// Files compiled into the binary, written to the cache to run.
    Embedded(Arc<dyn Fn(&Path) -> io::Result<PathBuf> + Send + Sync>),
}

pub(crate) enum InitialCapture {
    Agent(WindowAgent),
    Picker(moonframe_core::CapturePicker),
}

impl Moonframe {
    /// Bind an explicitly configured, session-scoped desktop service.
    #[cfg(feature = "desktop")]
    pub fn desktop(mut self, host: moonframe_providers::desktop::DesktopHost) -> Self {
        self.providers.desktop = Some(host);
        self
    }

    /// Arm one authorized Inspect Element capture in the initial workspace.
    /// The host receives the result privately, including a failed selection.
    /// Replaces any previous picker or [window agent](Self::window_agent).
    pub fn capture_on_pick(mut self, picker: moonframe_core::CapturePicker) -> Self {
        self.capture = Some(InitialCapture::Picker(picker));
        self
    }

    /// Serve a private Inspect Element session until the initial window closes.
    /// Replaces any previous agent or [picker](Self::capture_on_pick).
    pub fn window_agent(mut self, agent: WindowAgent) -> Self {
        self.capture = Some(InitialCapture::Agent(agent));
        self
    }

    /// Build a read-only [`WindowAgent`] with Track 3 v2 causal inspection enabled.
    pub fn causal_window_agent(
        grant: moonframe_core::CaptureGrant<'_>,
    ) -> (WindowAgent, moonframe_providers::window_agent::AgentClient) {
        agent::causal_window_agent(grant)
    }

    /// The app `name` (a-z, 0-9, `-` and `_`): its folders are
    /// `~/.config/<name>`, `~/.cache/<name>` and `~/.local/state/<name>`.
    /// Its title is the name until [`title`](Self::title) says another,
    /// and its id `dev.moonframe.<name>`.
    pub fn new(name: &str) -> Self {
        let mut identity = Identity::starter();
        identity.name = name.to_owned();
        identity.id = format!("dev.moonframe.{name}");
        identity.title = name.to_owned();
        identity.hosted = true;
        identity.updates = None;
        let mut providers = moonframe_providers::ProviderOptions::default();
        let mut errors = Vec::new();
        let windows = crate::app::Windows::default();
        // Moonframe's own capabilities, which any app's providers may list.
        let own = [
            providers.capabilities.moonframe(
                crate::web_page::NAME,
                crate::web_page::Page,
                crate::web_page::bounds(),
            ),
            providers.capabilities.moonframe(
                crate::view_access::NAME,
                crate::view_access::View(windows.clone()),
                crate::view_access::bounds(),
            ),
        ];
        errors.extend(own.into_iter().filter_map(Result::err));
        let natives = crate::natives::natives(&windows);
        Self {
            entries: Default::default(),
            view_diagnostics: None,
            providers,
            windows,
            errors,
            single_instance: false,
            visible_mods_only: false,
            options: Vec::new(),
            on_options: None,
            log: format!("error,moonframe=info,{}=info", name.replace('-', "_")),
            capture: None,
            identity,
            app: None,
            project: None,
            keep: Vec::new(),
            agent: AgentHints::default(),
            log_layers: Vec::new(),
            natives,
            views: built_in_views(),
            panel: None,
            launcher: None,
            assets: None,
            #[cfg(feature = "tokio")]
            runtime: None,
            #[cfg(feature = "speech")]
            speech_engines: Vec::new(),
        }
    }

    /// Runs one instance at a time, per user folder and profile: a second
    /// launch brings the running window forward, hands it the links its
    /// command line carried (to `app/url`, as an opened link), and quits.
    pub fn single_instance(mut self) -> Self {
        self.single_instance = true;
        self
    }

    /// Only render mods that are mounted in the shell, open in a mod window,
    /// or placed in a region, keeping closed mods asleep across provider updates.
    pub fn visible_mods_only(mut self, enabled: bool) -> Self {
        self.visible_mods_only = enabled;
        self
    }

    /// For an app that runs once ([`single_instance`](Self::single_instance)),
    /// at the very top of its `main`, before any start-up of its own: when
    /// the app is already running, asks it to come forward with the links on
    /// the command line and returns the code to exit with. Otherwise
    /// returns `None` and this launch holds the instance lock: go on with the
    /// app's start-up, then [`run`](Self::run) this same builder, set up as
    /// it will run (its name, app folder and [`option`](Self::option)s
    /// choose which instance it is; the options' hook runs here, once).
    /// Commands that open no window (`--check`, `mod`, `--help`, ...) and
    /// apps without `single_instance` always get `None`.
    ///
    /// ```no_run
    /// # use moonframe::Moonframe;
    /// # use std::process::ExitCode;
    /// fn main() -> ExitCode {
    ///     let mut app = Moonframe::new("notes").single_instance();
    ///     if let Some(code) = app.hand_over_if_running() {
    ///         return code;
    ///     }
    ///     // The app's own start-up: its store, its services...
    ///     app.run()
    /// }
    /// ```
    pub fn hand_over_if_running(&mut self) -> Option<ExitCode> {
        crate::cli::hand_over_if_running(self)
    }

    /// The starter app: `moonframe`, on the `app/` folder of this
    /// repository or its bundle.
    pub fn starter() -> Self {
        Self {
            identity: Identity::starter(),
            ..Self::new("moonframe")
        }
    }

    /// Its name in the menu bar, the About panel and its bundle.
    pub fn title(mut self, title: &str) -> Self {
        self.identity.title = title.to_owned();
        self
    }

    /// Its id for the window system and its bundle, such as
    /// `dev.example.notes`.
    pub fn app_id(mut self, id: &str) -> Self {
        self.identity.id = id.to_owned();
        self
    }

    /// Its icon, a square PNG (512 pixels is plenty), for the Dock and the
    /// About panel; an `icon.png` in its app folder takes precedence.
    pub fn icon(mut self, png: &'static [u8]) -> Self {
        self.identity.icon = Some(png);
        self
    }

    /// Its version, for its bundle: usually `env!("CARGO_PKG_VERSION")`.
    pub fn version(mut self, version: &str) -> Self {
        version.clone_into(&mut self.identity.version);
        self
    }

    /// The GitHub repository whose releases update it, `owner/repo`: the
    /// app menu gets **Check for Updates…**, which compares the newest
    /// release's tag (`v1.2.3`) with [`version`](Self::version), and on
    /// macOS installs its `.dmg` over the running `.app` and starts again.
    /// An installed or release build also checks by itself every hour.
    /// Requires the `updates` feature to check or install; without it this
    /// only records the repository in the app's metadata.
    pub fn updates(mut self, repo: &str) -> Self {
        if crate::update::valid_repo(repo) {
            self.identity.updates = Some(repo.to_owned());
        } else {
            eprintln!("`{repo}` is no GitHub repository (owner/repo): no updates");
        }
        self
    }

    /// What its release tags start with, such as `notes-v` for `notes-v1.2.3`,
    /// when the repository [`updates`](Self::updates) names releases other
    /// apps too. Without it the app takes the repository's latest release.
    pub fn update_tags(mut self, prefix: &str) -> Self {
        self.identity.update_tags = Some(prefix.to_owned());
        self
    }

    /// A URL scheme it opens, such as `notes`: its bundle claims it, and a
    /// `notes:` link opened anywhere (a browser, another app, `open
    /// notes:/new`) brings the app forward and reaches every mod in its
    /// front window that subscribes to `app/url`. Call it once per
    /// scheme. The same as `schemes` in an app's `moonframe.toml`; only an
    /// app running from its bundle (macOS) hears its links.
    pub fn url_scheme(mut self, scheme: &str) -> Self {
        if crate::packages::valid_scheme(scheme) {
            self.identity.schemes.push(scheme.to_owned());
        } else {
            eprintln!(
                "`{scheme}` is not a URL scheme an app may claim (a-z first, then a-z 0-9 + - .; \
                 not http, file, mailto, ...): no links"
            );
        }
        self
    }

    /// Its app folder, while it runs from its sources: usually
    /// `concat!(env!("CARGO_MANIFEST_DIR"), "/app")`, so edits show live. A
    /// bundle's own `Resources/app` takes precedence, and `DIR` on the
    /// command line over both.
    pub fn app_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.app = Some(AppSource::Dir(dir.into()));
        self
    }

    /// The source checkout for an embedded app's debug branch bar, usually
    /// `env!("CARGO_MANIFEST_DIR")` in the host crate. This works even when
    /// Cargo's target folder is outside the checkout. An app folder selected
    /// with `app_dir`, on the command line, or from a bundle takes precedence.
    pub fn project_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.project = Some(dir.into());
        self
    }

    /// Its app folder compiled into the binary, for an app shipped as a
    /// lone executable: written to `~/.cache/<name>/app/<hash>` to run.
    /// Set [`project_dir`](Self::project_dir) to name its source checkout in
    /// the debug branch bar; without it, embedded files show no branch bar.
    ///
    /// ```ignore
    /// #[derive(moonframe::rust_embed::RustEmbed)]
    /// #[crate_path = "moonframe::rust_embed"]
    /// #[folder = "app"]
    /// struct AppFiles;
    ///
    /// moonframe::Moonframe::new("notes")
    ///     .project_dir(env!("CARGO_MANIFEST_DIR"))
    ///     .embedded_app::<AppFiles>()
    /// ```
    pub fn embedded_app<E: rust_embed::RustEmbed + 'static>(mut self) -> Self {
        self.app = Some(AppSource::Embedded(Arc::new(|cache| {
            crate::embed::materialize::<E>(cache, "app")
        })));
        self
    }

    /// Keeps the starter's mods `names` (from its `app/mods`) under the
    /// app, as a profile's `keep` does: `["terminal"]`, say.
    pub fn keep<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.keep.extend(names.into_iter().map(str::to_owned));
        self
    }

    /// More for an agent changing this app through the `feedback` mod's
    /// sparkles, after Moonframe's own short guide: its conventions, which
    /// files hold what, what not to touch. Usually
    /// `include_str!("agent.md")`.
    pub fn agent_guide(mut self, guide: &str) -> Self {
        self.agent.guide = Some(guide.to_owned());
        self
    }

    /// The shell command an agent checks its change with, instead of this
    /// executable's own `--check` on the same folders (which needs no
    /// build and takes about a second).
    pub fn agent_check(mut self, command: &str) -> Self {
        self.agent.check = Some(command.to_owned());
        self
    }

    /// A native provider, `name`: Rust that publishes `app.<name>` and
    /// answers the mods' messages. The app folder runs it with a
    /// `providers/<name>/provider.toml` holding `kind = "native"`. `make`
    /// is called each time the provider starts.
    pub fn native<N: Native + 'static>(
        mut self,
        name: &str,
        make: impl Fn() -> N + Send + Sync + 'static,
    ) -> Self {
        self.natives.insert(
            name.to_owned(),
            Arc::new(move || Box::new(make()) as Box<dyn Native>),
        );
        self
    }

    /// Permissions of the app's own for the plugins people install, beside
    /// Moonframe's (`chats.read`, ...): what each says to the user, whose data
    /// it lets a plugin read, and what each message to a native provider
    /// takes. A plugin names them in its `moonframe.toml`, and the user is
    /// asked as it is installed. The app's own mods need none. Called once.
    pub fn permissions(self, permissions: moonframe_core::HostPermissions) -> Self {
        crate::packages::declare_permissions(permissions);
        self
    }

    /// What the app is connected to beyond Moonframe's own, such as the
    /// accounts its server keeps: Settings lists `service`'s connections and
    /// who may read each, and [`connections::shared`](crate::connections::shared)
    /// asks the user for it. A second one of the same name replaces the first.
    #[cfg(feature = "connections")]
    pub fn connections(self, name: &str, service: impl crate::connections::Service) -> Self {
        crate::connections::shared().add(name, service).forever();
        self
    }

    /// A speech engine the app answers in its own Rust, `name` (shown as
    /// `title`): the `speech` provider lists it in `app.speech.engines` as
    /// kind `host` beside the engines its settings name. Unless `prefer` in
    /// the settings orders it, a ready one is chosen first, and one not
    /// ready (its [`crate::SpeechEngine::status`] says why) falls back to the
    /// others. Calls add to each other; one with a name already given
    /// replaces that engine.
    #[cfg(feature = "speech")]
    pub fn speech_engine(
        mut self,
        name: &str,
        title: &str,
        engine: impl crate::SpeechEngine,
    ) -> Self {
        // A second engine of one name stands in for the first.
        self.speech_engines.retain(|engine| engine.name() != name);
        self.speech_engines
            .push(moonframe_speech::HostEngine::new(name, title, engine));
        let hosts = self.speech_engines.clone();
        self.natives.insert(
            "speech".to_owned(),
            Arc::new(move || moonframe_speech::native_with(hosts.clone())),
        );
        self
    }

    /// A native provider written with `async fn`, as [`Moonframe::native`]
    /// takes one: each call is awaited in turn on the provider's thread,
    /// with sockets and timers on the app's tokio runtime.
    #[cfg(feature = "tokio")]
    pub fn native_async<N: moonframe_providers::AsyncNative>(
        mut self,
        name: &str,
        make: impl Fn() -> N + Send + Sync + 'static,
    ) -> Self {
        self.natives.insert(
            name.to_owned(),
            Arc::new(move || moonframe_providers::async_native(make())),
        );
        self
    }

    /// The tokio runtime async providers and [`crate::on_runtime`] use: the
    /// app's own, so they share its clients and pools. Without one, `run`
    /// takes the multi-thread runtime it is called in (`#[tokio::main]`),
    /// else one is made when first needed. A current-thread runtime is
    /// passed over: the window holds the main thread, so it would never run.
    #[cfg(feature = "tokio")]
    pub fn tokio(mut self, runtime: moonframe_providers::tokio::runtime::Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    /// A view, `name`, that the app's Luau places with
    /// `ui.view { name = "<name>", id = "...", props = {...} }`. `make`
    /// makes it the first time a mod draws it; it is kept by the mod and
    /// `id`, and told of new props by [`HostView::set_props`].
    pub fn view<T: HostView>(
        mut self,
        name: &str,
        make: impl Fn(&ViewInit, &mut Window, &mut Context<T>) -> T + 'static,
    ) -> Self {
        self.views.insert(name, make);
        self
    }

    /// The app's own assets, for its views: GPUI asks them first, so a path
    /// they hold wins over Moonframe's, and the rest fall through to it.
    /// `icons/app-NAME.svg` among them is the icon mods name `app-NAME`
    /// (`ui.icon "app-NAME"`), drawn in the text's color as Moonframe's are;
    /// one they lack draws a placeholder (`MISSING_APP_ICON`).
    pub fn assets(mut self, assets: impl AssetSource) -> Self {
        self.assets = Some(Arc::new(assets));
        self
    }

    /// The menu bar, built by the app from its own state each time the bar
    /// is set: an app with commands of its own keeps its menus, and
    /// Moonframe adds the app's shell menus and its Developer menu before
    /// Window and Help. Call [`refresh_menus`](crate::refresh_menus) when
    /// what they show changes. Called on the thread that runs the app.
    pub fn menus(self, build: impl Fn(&gpui_kit::App) -> Vec<gpui_kit::Menu> + 'static) -> Self {
        crate::host_menus::set(std::rc::Rc::new(build));
        self
    }

    /// The app shows its plugins in Settings of its own, with a
    /// [`PluginsPage`](crate::PluginsPage): `open` turns to it, on the list
    /// or on the settings the plugin's mod of this name draws. **Plugins…**
    /// and what asks for a plugin's settings then go there, instead of to a
    /// window of Moonframe's. Called on the thread that runs the app.
    pub fn plugins_in_settings(
        self,
        open: impl Fn(Option<&str>, &mut gpui_kit::App) + 'static,
    ) -> Self {
        crate::plugins_page::set(std::rc::Rc::new(open));
        self
    }

    /// Adds a layer of the app's own to the log, beside Moonframe's output
    /// to stderr: an app that keeps its own log file or crash reports sees
    /// every event, whatever `RUST_LOG` lets through to stderr.
    pub fn log_layer(mut self, layer: LogLayer) -> Self {
        self.log_layers.push(layer);
        self
    }

    /// The log filter used when `RUST_LOG` is not set.
    pub fn log(mut self, filter: &str) -> Self {
        filter.clone_into(&mut self.log);
        self
    }

    /// Runs as a menu bar app, on macOS: no Dock icon, and the main window
    /// is a panel under the menu bar item of the mod `owner`
    /// (`app:status-item`). A click on the item shows it, a click elsewhere
    /// hides it, and so do closing it, minimizing it and Cmd-W: the app
    /// quits only on Quit. The item's menu opens on a right click. While
    /// `owner` shows no item, the app keeps its Dock icon and the window is a
    /// normal one, so the app is never out of reach. Elsewhere, and without
    /// the `status-item` feature, the window stays a normal one.
    pub fn panel(mut self, owner: &str) -> Self {
        self.panel = Some(owner.to_owned());
        self
    }

    /// Runs as a launcher, with the `launcher` feature: no Dock icon, and the
    /// main window, transparent and without a frame, is shown over any app by
    /// the system-wide shortcut `keys` (`"alt-space"`) and hidden by it, by a
    /// click elsewhere and by `close-window`. It stays open while hidden, so
    /// showing it again waits for nothing.
    ///
    /// macOS, Windows and X11. A Wayland desktop lets no app hold keys: with
    /// [`single_instance`](Self::single_instance), starting the app again
    /// shows or hides it, for the user to bind to a shortcut there.
    pub fn launcher(mut self, keys: &str) -> Self {
        self.launcher = Some(keys.to_owned());
        self
    }

    /// Reads the command line and runs: the window, or `--check`, `mod`,
    /// `app`, `init` and `bundle`. Returns once the app quits.
    pub fn run(self) -> ExitCode {
        // Started as a helper for a read the app runs apart (see
        // `crate::helper`): only that, no window.
        if let Some(code) = crate::helper::serve() {
            return code;
        }
        if !self.errors.is_empty() {
            for error in &self.errors {
                eprintln!("{error}");
            }
            return ExitCode::FAILURE;
        }
        crate::cli::main(self)
    }
}

/// The views every app has: the one an agent's question shows in,
/// `ui.agent_map`'s, with the `agent-map` feature,
/// `ui.diagram`'s, with `diagram`,
/// `ui.web_view`'s, with `web-view`,
/// `ui.html`'s, with `html`, and `ui.tracks`'s, with `tracks`.
pub(crate) fn built_in_views() -> Registry {
    let mut views = Registry::default();
    crate::question::in_chat::register(&mut views);
    #[cfg(feature = "agent-map")]
    crate::agent_map::register(&mut views);
    #[cfg(feature = "diagram")]
    crate::diagram::register(&mut views);
    #[cfg(all(feature = "web-view", target_os = "macos"))]
    crate::web_view::register(&mut views);
    #[cfg(feature = "html")]
    crate::html::register(&mut views);
    #[cfg(feature = "tracks")]
    crate::tracks::register(&mut views);
    views
}

#[cfg(all(test, feature = "speech"))]
mod tests {
    use {super::Moonframe, crate::SpeechEngine, std::path::Path};

    struct Silent;

    impl SpeechEngine for Silent {
        fn status(&self) -> Result<(), String> {
            Ok(())
        }

        fn transcribe(&self, _: &Path, _: &crate::SpeechCancel) -> Result<String, String> {
            Ok(String::new())
        }
    }

    #[test]
    fn speech_engines_add_up_and_replace_the_speech_provider() {
        let built_in = Moonframe::new("acme").natives;
        let app = Moonframe::new("acme")
            .speech_engine("one", "One", Silent)
            .speech_engine("two", "Two", Silent)
            .speech_engine("one", "One again", Silent);
        let names: Vec<&str> = app
            .speech_engines
            .iter()
            .map(|engine| engine.name())
            .collect();
        // The second "one" stands in for the first.
        assert_eq!(names, ["two", "one"]);
        let (ours, theirs) = (&app.natives["speech"], &built_in["speech"]);
        assert!(!std::sync::Arc::ptr_eq(ours, theirs));
    }
}
