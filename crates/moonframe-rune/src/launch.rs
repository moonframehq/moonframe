//! The same builder as `moonframe::Moonframe`, so an app chooses its renderer
//! with one line (`extern crate moonframe_rune as moonframe;`) and keeps its
//! code. It finds the same folders, keeps state in the same place, and runs
//! the same providers; what it lacks are the commands (`mod`, `app`, `init`,
//! `bundle`), which `moonframe` keeps.

pub(crate) mod agent;

use {
    crate::{Ui, capture_delay, persist, profiles, provider_events, watch},
    moonframe_core::{AppLayer, Appearance, Data, Roots, Workspace},
    moonframe_mux::Backends,
    moonframe_packages::{
        IDENTITY, Identity, packages,
        paths::{self, Folders},
    },
    moonframe_providers::{
        AsyncHostCapability, HostCallLimits, HostCapability, Native, Natives, ProviderOptions,
        Providers, window_agent::WindowAgent,
    },
    rune::{App, AppSpec, El, ImageCache, Waker, WindowHandle},
    std::{
        cell::RefCell,
        collections::HashMap,
        fs, io,
        path::{Path, PathBuf},
        process::ExitCode,
        rc::Rc,
        sync::Arc,
    },
};

/// A view an app writes in Rust: its element for `props`, drawn each frame.
pub type View = Rc<dyn Fn(&Data) -> El>;

/// What the window opens at when the shell names no size.
const SIZE: (f32, f32) = (1200., 800.);

/// What the command line asks of Moonframe; the rest of it is Rune's.
#[derive(Debug, Default, PartialEq)]
struct Given {
    /// Optional positional app folder `DIR` (mirrors GPUI `moonframe DIR`).
    builtin: Option<PathBuf>,
    /// `--user DIR`, or `None` inside for `--no-user`.
    user: Option<Option<PathBuf>>,
    profile: Option<String>,
    /// The words after `app`.
    apps: Option<Vec<String>>,
    config: Option<Vec<String>>,
    check: bool,
    rest: Vec<String>,
}

impl Given {
    fn read(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut given = Self::default();
        let mut arguments = arguments.into_iter();
        let mut prev_was_flag = false;
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--user" => {
                    let folder = arguments.next().ok_or("--user needs a folder")?;
                    given.user = Some(Some(PathBuf::from(folder)));
                    prev_was_flag = false;
                },
                "--no-user" => {
                    given.user = Some(None);
                    prev_was_flag = false;
                },
                "--profile" => {
                    let profile = arguments.next().ok_or("--profile needs a name")?;
                    if !packages::valid_name(&profile) {
                        return Err(format!(
                            "`{profile}` is not a profile name: use a-z, 0-9, - and _"
                        ));
                    }
                    given.profile = Some(profile);
                    prev_was_flag = false;
                },
                "--check" => {
                    given.check = true;
                    prev_was_flag = false;
                },
                "config" if given.rest.is_empty() && given.builtin.is_none() => {
                    given.config = Some(arguments.by_ref().collect());
                    prev_was_flag = false;
                },
                "app" | "apps" if given.rest.is_empty() && given.builtin.is_none() => {
                    given.apps = Some(arguments.by_ref().collect());
                    prev_was_flag = false;
                },
                other if !other.starts_with('-') && !prev_was_flag && given.builtin.is_none() => {
                    given.builtin = Some(PathBuf::from(argument));
                    prev_was_flag = false;
                },
                _ => {
                    prev_was_flag = argument.starts_with('-');
                    given.rest.push(argument);
                },
            }
        }
        Ok(given)
    }
}

/// Where the host's own app folder comes from.
#[derive(Clone)]
pub(crate) enum AppSource {
    /// A folder on disk: the app's sources while it is developed.
    Dir(PathBuf),
    /// Files compiled into the binary, written to the cache to run.
    Embedded(Arc<dyn Fn(&Path) -> io::Result<PathBuf> + Send + Sync>),
}

enum Capture {
    Agent(WindowAgent),
    Picker(moonframe_core::CapturePicker),
}

/// An app on Moonframe, drawn with Rune.
pub struct Moonframe {
    capture: Option<Capture>,
    source_root: Option<PathBuf>,
    identity: Identity,
    app: Option<AppSource>,
    keep: Vec<String>,
    natives: Natives,
    pub(crate) provider_options: ProviderOptions,
    pub(crate) errors: Vec<String>,
    views: HashMap<String, View>,
    log: String,
}

impl Moonframe {
    /// Allow the built-in DevTools Source editor to read and save a picked
    /// Luau file in this trusted project. Pass the absolute app directory.
    /// Disabled by default and in sealed builds. Never enable for untrusted
    /// projects, component overrides or packages.
    #[must_use]
    pub fn devtools_source(mut self, root: impl Into<PathBuf>) -> Self {
        self.source_root = Some(root.into());
        self
    }

    pub(crate) fn configure_source_files(
        &mut self,
        ui: &mut Ui,
        post: impl Fn(fn(&mut Ui, &mut rune::Tx) -> bool) + Send + 'static,
    ) {
        if let Some(root) = self.source_root.take() {
            ui.enable_source_files(root, post);
        }
    }

    /// Bind desktop actions to this trusted host. Disabled by default.
    /// Mod windows share the main workspace and its single session.
    #[cfg(feature = "desktop")]
    #[must_use]
    pub fn desktop(mut self, host: moonframe_providers::desktop::DesktopHost) -> Self {
        self.provider_options.desktop = Some(host);
        self
    }

    /// Registers a namespaced host capability for Wasm and portable providers.
    #[must_use]
    pub fn capability(mut self, name: &str, cap: impl HostCapability) -> Self {
        if let Err(error) = self.provider_options.capabilities.capability(name, cap) {
            self.errors.push(error);
        }
        self
    }

    /// Registers an asynchronous namespaced host capability for Wasm and
    /// portable providers.
    #[must_use]
    pub fn capability_async(mut self, name: &str, cap: impl AsyncHostCapability) -> Self {
        if let Err(error) = self
            .provider_options
            .capabilities
            .capability_async(name, cap)
        {
            self.errors.push(error);
        }
        self
    }

    /// Sets size, timeout and concurrency limits for provider host-calls.
    #[must_use]
    pub fn host_call_limits(mut self, limits: HostCallLimits) -> Self {
        self.provider_options.capabilities.limits = limits;
        self
    }

    /// Registers the optional `desktop.objects` and `desktop.actions` host
    /// capabilities for Wasm and portable providers.
    #[cfg(feature = "desktop")]
    #[must_use]
    pub fn desktop_capabilities(
        mut self,
        desktop: moonframe_providers::desktop::DesktopCapabilities,
    ) -> Self {
        if let Err(error) = self.provider_options.capabilities.register_desktop(desktop) {
            self.errors.push(error);
        }
        self
    }

    /// Arm one authorized Inspect Element capture in the initial workspace.
    /// The host receives the result privately, including a failed selection.
    /// Replaces any earlier picker or window agent.
    pub fn capture_on_pick(mut self, picker: moonframe_core::CapturePicker) -> Self {
        self.capture = Some(Capture::Picker(picker));
        self
    }

    /// Attach a private Inspect Element session to the initial window only.
    /// Replaces any earlier picker or window agent.
    pub fn window_agent(mut self, agent: WindowAgent) -> Self {
        self.capture = Some(Capture::Agent(agent));
        self
    }

    /// Build a read-only [`WindowAgent`] with Track 3 v2 causal inspection enabled.
    pub fn causal_window_agent(
        grant: moonframe_core::CaptureGrant<'_>,
    ) -> (WindowAgent, moonframe_providers::window_agent::AgentClient) {
        agent::causal_window_agent(grant)
    }

    pub(crate) fn configure_capture(&mut self, ui: &mut Ui) {
        match self.capture.take() {
            Some(Capture::Agent(agent)) => ui.window_agent = Some(agent),
            Some(Capture::Picker(picker)) => ui.workspace_mut().arm_capture(picker),
            None => {},
        }
    }

    /// The app `name`, with the folders `moonframe::Moonframe::new` gives it.
    pub fn new(name: &str) -> Self {
        let mut identity = Identity::starter();
        identity.name = name.to_owned();
        identity.id = format!("dev.moonframe.{name}");
        identity.title = name.to_owned();
        identity.hosted = true;
        identity.updates = None;
        Self {
            log: format!("error,moonframe=info,{}=info", name.replace('-', "_")),
            capture: None,
            source_root: None,
            identity,
            app: None,
            keep: Vec::new(),
            natives: crate::natives::natives(),
            provider_options: ProviderOptions::default(),
            errors: Vec::new(),
            views: HashMap::new(),
        }
    }

    /// The starter app: `moonframe`, on the `app/` folder of this checkout or
    /// of the bundle it runs from.
    pub fn starter() -> Self {
        Self {
            identity: Identity::starter(),
            ..Self::new("moonframe")
        }
    }

    pub fn title(mut self, title: &str) -> Self {
        title.clone_into(&mut self.identity.title);
        self
    }

    pub fn app_id(mut self, id: &str) -> Self {
        id.clone_into(&mut self.identity.id);
        self
    }

    pub fn icon(mut self, png: &'static [u8]) -> Self {
        self.identity.icon = Some(png);
        self
    }

    pub fn version(mut self, version: &str) -> Self {
        version.clone_into(&mut self.identity.version);
        self
    }

    /// Recorded in its metadata; a Rune build has no Check for Updates yet.
    pub fn updates(mut self, repo: &str) -> Self {
        self.identity.updates = Some(repo.to_owned());
        self
    }

    /// Recorded with [`updates`](Self::updates).
    pub fn update_tags(mut self, prefix: &str) -> Self {
        self.identity.update_tags = Some(prefix.to_owned());
        self
    }

    pub fn app_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.app = Some(AppSource::Dir(dir.into()));
        self
    }

    /// Only the branch bar reads this on GPUI, and a Rune build has none.
    #[must_use]
    pub fn project_dir(self, _: impl Into<PathBuf>) -> Self {
        self
    }

    pub fn embedded_app<E: rust_embed::RustEmbed + 'static>(mut self) -> Self {
        self.app = Some(AppSource::Embedded(Arc::new(|cache| {
            crate::embed::materialize::<E>(cache, "app")
        })));
        self
    }

    pub fn keep<'a>(mut self, names: impl IntoIterator<Item = &'a str>) -> Self {
        self.keep.extend(names.into_iter().map(str::to_owned));
        self
    }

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

    /// A view, `name`, that the app's Luau places with `ui.view`. Unlike
    /// GPUI's, it holds no state of its own: `draw` gives its element for the
    /// `props` of the moment.
    pub fn view(mut self, name: &str, draw: impl Fn(&Data) -> El + 'static) -> Self {
        self.views.insert(name.to_owned(), Rc::new(draw));
        self
    }

    pub fn log(mut self, filter: &str) -> Self {
        filter.clone_into(&mut self.log);
        self
    }

    /// The folders this run uses, as `moonframe`'s command line works them
    /// out with no arguments.
    fn folders(&self) -> Folders {
        let bundled = paths::bundled();
        let (builtin, host) = match self.app.as_ref().filter(|_| self.identity.hosted) {
            Some(source) => {
                let selected = paths::resources().map(|dir| dir.join("app"));
                (
                    crate::embed::toolbox_folder(),
                    Some(AppLayer {
                        path: selected.unwrap_or_else(|| crate::embed::host_app(source)),
                        keep: self.keep.clone(),
                    }),
                )
            },
            None => (crate::embed::builtin(), None),
        };
        Folders {
            builtin,
            host,
            user: paths::user(),
            profile: bundled.as_ref().map(|bundle| bundle.name.clone()),
            bundled,
        }
    }

    /// Runs the window, or with `--check` loads every module and says what is
    /// wrong. Rune reads its own flags, such as `--snap out.png`.
    pub fn run(mut self) -> ExitCode {
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&self.log)),
            )
            .with_writer(io::stderr)
            .init();
        if !self.errors.is_empty() {
            for error in &self.errors {
                eprintln!("{error}");
            }
            return ExitCode::FAILURE;
        }
        let name = self.identity.name.clone();
        if !packages::valid_name(&name) {
            eprintln!("`{name}` cannot name an app: use a-z, 0-9, - and _");
            return ExitCode::from(2);
        }
        if self.identity.hosted && self.app.is_none() {
            eprintln!(
                "{name}: the app names no folder: call `Moonframe::app_dir` or `embedded_app`"
            );
            return ExitCode::from(2);
        }
        // Only ever set here, and `run` is called once.
        let _ = IDENTITY.set(self.identity.clone());
        if let Ok(here) = std::env::current_dir() {
            moonframe_providers::set_launch_dir(&here);
        }
        if let Some(resources) = paths::resources() {
            moonframe_providers::set_payload(&resources.join("payload"));
        }
        let argv: Vec<String> = std::env::args().skip(1).collect();
        let (argv, agent_config) = match agent::parse_cli(argv) {
            Ok(parsed) => parsed,
            Err(problem) => {
                eprintln!("{name}: {problem}");
                return ExitCode::from(2);
            },
        };
        let given = match Given::read(argv) {
            Ok(given) => given,
            Err(problem) => {
                eprintln!("{name}: {problem}");
                return ExitCode::from(2);
            },
        };
        if agent_config.is_some() && (given.check || given.apps.is_some() || given.config.is_some())
        {
            eprintln!("{name}: --agent requires opening a window");
            return ExitCode::from(2);
        }
        let mut folders = self.folders();
        if let Some(dir) = given.builtin {
            if cfg!(feature = "sealed") {
                eprintln!("{name}: a sealed executable only runs its bundled app");
                return ExitCode::from(2);
            }
            if let Some(host) = &mut folders.host {
                host.path = dir;
            } else {
                folders.builtin = dir;
            }
        }
        if let Some(user) = given.user {
            folders.user = user;
        }
        folders.profile = given.profile.or(folders.profile);
        paths::set_user_folder(folders.user.clone());
        if let Some(words) = &given.apps {
            let Some(user) = &folders.user else {
                eprintln!("{name} app: profiles go in the user's folder; drop --no-user");
                return ExitCode::from(2);
            };
            return profiles::run(user, &folders.shipped(), words);
        }
        if let (Some(profile), Some(user), None) =
            (&folders.profile, &folders.user, &folders.bundled)
            && !paths::profile(user, profile).is_dir()
        {
            eprintln!("{name}: no profile `{profile}`; `{name} app link DIR` adds one");
            return ExitCode::from(2);
        }
        if let Some(words) = &given.config {
            return crate::settings::config::run(&folders, words);
        }
        if let Some(profile) = &folders.profile {
            moonframe_providers::set_profile(profile);
        }
        if given.check {
            let roots = folders.roots();
            return on_a_view_stack(move || checked(roots));
        }
        if let Some(config) = agent_config
            && self.capture.is_none()
        {
            match agent::attach(config) {
                Ok(agent) => self.capture = Some(Capture::Agent(agent)),
                Err(problem) => {
                    eprintln!("{name}: {problem}");
                    return ExitCode::from(2);
                },
            }
        }
        if let Some(own) = folders.own()
            && let Err(error) = fs::create_dir_all(&own)
        {
            tracing::warn!("cannot create {}: {error}", own.display());
        }
        let title: &'static str = Box::leak(folders.title().into_boxed_str());
        let namespace = paths::namespace(folders.profile.as_deref());
        let backends = Arc::new(Backends::for_app(&namespace));
        // `--no-user` is a fresh run: it neither reads nor writes saved state.
        let store = folders
            .user
            .as_ref()
            .and_then(|_| persist::open(&backends, folders.profile.as_deref()));
        let entries = moonframe_core::entries::Entries::default();
        moonframe_providers::set_entries(entries.clone());
        crate::briefs::install();
        let mut ui = Ui::open(entries.apply(folders.roots()), store);
        ui.entries = crate::entries::EntryWatch::new(entries);
        self.configure_capture(&mut ui);
        ui.terminals.backends = backends;
        ui.icon = folders.icon();
        let files = folders.settings();
        ui.settings = files.first().cloned();
        if let Some(config) = crate::settings::config::read(&folders) {
            ui.workspace_mut().set_host("config", config);
        }
        let saved = files
            .iter()
            .find_map(|file| crate::settings::get(file, crate::settings::APPEARANCE));
        if let Some(appearance) = saved.as_deref().and_then(Appearance::named) {
            ui.show_appearance(appearance);
        }
        crate::dock::set_name(title);
        // Set once the window is up, as GPUI does: AppKit, finishing its
        // launch, puts back the binary's own (`exec`) over one set before.
        let icon = ui.icon.clone();
        let size = ui.workspace().chrome().size.unwrap_or(SIZE);
        let mut app = App::new(AppSpec {
            setup: Some(setup),
            poll: Some(crate::poll),
            on_key: Some(crate::on_key),
            ..AppSpec::new(title, size, crate::unused_init, crate::view)
        });
        if tracing::enabled!(target: "moonframe::interaction", tracing::Level::TRACE) {
            app = app.on_frame_encoded(|frame| {
                if frame.outcome() == rune::FrameOutcome::Drawn {
                    moonframe_core::perf::mark("submitted", "rune");
                    // Only the main app installs this hook. A submission has no
                    // evidence of which provider rows it contains or of scanout.
                    if frame.window() == Some("main") {
                        tracing::trace!(target: "moonframe::interaction", renderer="rune",
                            window="main", frame=frame.seq(), stage="submitted");
                    }
                }
            });
        }
        ui.app = Some(app.handle());
        let handle = app.handle();
        self.configure_source_files(&mut ui, move |drain| handle.update_if(drain));
        ui.natives = self.natives;
        ui.provider_options = Some(self.provider_options);
        ui.views = self.views;
        // A window, hidden until asked for, for each mod to open in.
        crate::windows::add(&mut app, &mut ui);
        let ready = app.handle();
        let parent: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
        ui.browsers.parent = Rc::clone(&parent);
        app.args(given.rest)
            .modifier_keys()
            .init(move || ui)
            .on_close(|ui, tx| {
                ui.source_access = None;
                ui.close_agent(tx);
            })
            .on_ready(move |window| {
                if let Err(problem) = crate::dock::set_icon(icon.as_deref()) {
                    tracing::warn!("no Dock icon: {problem}");
                }
                *parent.borrow_mut() = Some(window.clone());
                // An idle window polls no more: what waited for it has to hear.
                ready.update(|_, _| {});
            })
            .run();
        ExitCode::SUCCESS
    }
}

/// Starts the providers: their events wake the window from their threads.
pub(crate) fn setup(ui: &mut Ui, waker: Waker) {
    ui.images = Some(ImageCache::new(Arc::clone(&waker)));
    ui.waker = Some(Arc::clone(&waker));
    ui.shared.add_waker(Arc::clone(&waker));
    // A mod's window draws what the main window's providers said.
    if let Some(name) = &ui.shows {
        ui.shared.opening_step(name, "set up");
        return;
    }
    if let Some(handle) = ui.app.clone() {
        ui.install_agent(move |drain| handle.update_if(drain));
    }
    ui.entries.install(Arc::clone(&waker));
    let (notify, events) = provider_events(Arc::clone(&waker));
    let roots = ui.workspace().roots().clone();
    let wanted = ui.workspace().wanted_providers();
    let options = ui.provider_options.take().unwrap_or_default();
    #[cfg(feature = "desktop")]
    ui.install_desktop(&options);
    let providers = Providers::start_configured(
        roots,
        paths::builds(),
        notify,
        std::mem::take(&mut ui.natives),
        wanted,
        options,
    );
    ui.providers = Some(providers);
    ui.watching = watch::watching(ui, Arc::clone(&waker));
    ui.events = Some(events);
    ui.settle = capture_delay();
    if let Some(delay) = ui.settle {
        std::thread::sleep(delay);
    }
}

/// Loads every module and reports, as `moonframe --check` does.
/// Runs `run` with the stack views are read on: 8 MiB, the main thread's on
/// macOS and Linux. Windows gives its main thread 1 MiB, which a debug
/// build's frames reading a deep view (an example app, in CI) outgrow.
fn on_a_view_stack(run: impl FnOnce() -> ExitCode + Send + 'static) -> ExitCode {
    std::thread::Builder::new()
        .name("check".to_owned())
        .stack_size(8 * 1024 * 1024)
        .spawn(run)
        .ok()
        .and_then(|thread| thread.join().ok())
        .unwrap_or(ExitCode::FAILURE)
}

fn checked(roots: Roots) -> ExitCode {
    let workspace = Workspace::open_with_capabilities(roots, false, None, crate::compiled());
    let problems = workspace.problems();
    if problems.is_empty() {
        let mods: Vec<&str> = workspace.mod_names().collect();
        println!("ok: shell + {} mods: {}", mods.len(), mods.join(", "));
        return ExitCode::SUCCESS;
    }
    for (name, error) in problems {
        eprintln!("{name}: {error}");
    }
    ExitCode::FAILURE
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(words: &[&str]) -> Result<Given, String> {
        Given::read(words.iter().map(|word| (*word).to_owned()))
    }

    #[test]
    fn moonframes_flags_stay_and_runes_go_on_to_it() {
        let given = read(&["--user", "/u", "--profile", "notes", "--snap", "a.png"]).unwrap();
        assert_eq!(given.user, Some(Some(PathBuf::from("/u"))));
        assert_eq!(given.profile.as_deref(), Some("notes"));
        assert_eq!(given.rest, ["--snap", "a.png"]);
    }

    #[test]
    fn the_app_command_takes_all_that_follows() {
        let given = read(&["--user", "/u", "app", "link", "examples/demo", "--yes"]).unwrap();
        assert_eq!(given.apps.unwrap(), ["link", "examples/demo", "--yes"]);
    }

    #[test]
    fn a_profile_name_is_checked_before_a_path_is_made_of_it() {
        assert!(read(&["--profile", "../up"]).is_err());
        assert!(read(&["--user"]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rune_configured_startup_wires_host_capabilities_and_preserves_default_options() {
        struct Echo;
        impl HostCapability for Echo {
            fn call(
                &self,
                caller: &moonframe_providers::Caller,
                method: &str,
                args: &str,
            ) -> Result<String, String> {
                assert_eq!(caller.provider, "echo");
                assert_eq!(method, "echo");
                Ok(args.to_owned())
            }
        }
        let default_app = Moonframe::new("plain");
        assert!(default_app.errors.is_empty());
        assert!(
            !default_app
                .provider_options
                .capabilities
                .contains("acme.echo")
        );

        let configured = Moonframe::new("configured").capability("acme.echo", Echo);
        assert!(configured.errors.is_empty());
        assert!(
            configured
                .provider_options
                .capabilities
                .contains("acme.echo")
        );

        let guest_wat = r#"(component
          (import "moonframe:provider/host" (instance $host
            (export "host-call" (func (param "capability" string) (param "method" string)
              (param "args" string) (result (result string (error string)))))))
          (alias export $host "host-call" (func $call))
          (core module $mem
            (memory (export "memory") 1)
            (global $heap (mut i32) (i32.const 4096))
            (func (export "realloc") (param i32 i32 i32 i32) (result i32)
              (local $old i32) (local.set $old (global.get $heap))
              (global.set $heap (i32.add (global.get $heap) (local.get 3))) (local.get $old)))
          (core instance $mem (instantiate $mem))
          (alias core export $mem "memory" (core memory $memory))
          (alias core export $mem "realloc" (core func $realloc))
          (core func $call (canon lower (func $call) (memory $memory) (realloc $realloc)))
          (core module $guest
            (import "mem" "memory" (memory 1))
            (import "host" "call" (func $call (param i32 i32 i32 i32 i32 i32 i32)))
            (data (i32.const 100) "acme.echo")
            (data (i32.const 120) "echo")
            (data (i32.const 128) "{\22ok\22:true}")
            (func (export "start") (param i32 i32) (result i32) (i32.const 0))
            (func (export "tick") (result i32)
              (call $call (i32.const 100) (i32.const 9) (i32.const 120) (i32.const 4)
                (i32.const 128) (i32.const 11) (i32.const 16))
              (i32.store (i32.const 32) (i32.const 1))
              (i32.store (i32.const 36) (i32.load (i32.const 20)))
              (i32.store (i32.const 40) (i32.load (i32.const 24)))
              (i32.const 32))
            (func (export "receive") (param i32 i32) (result i32) (i32.const 48)))
          (core instance $guest (instantiate $guest
            (with "mem" (instance $mem))
            (with "host" (instance (export "call" (func $call))))))
          (func (export "start") (param "settings" string) (result (result (error string)))
            (canon lift (core func $guest "start") (memory $memory) (realloc $realloc)))
          (func (export "tick") (result (option string))
            (canon lift (core func $guest "tick") (memory $memory) (realloc $realloc)))
          (func (export "receive") (param "message" string) (result (option string))
            (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc))))"#;

        let dir = crate::tests::folder(
            r#"return mod { view = function(_, app)
                return ui.text(app.echo and app.echo.ok and "echo-ok" or "waiting")
            end }"#,
        );
        let provider = dir.path().join("providers/echo");
        fs::create_dir_all(&provider).unwrap();
        fs::write(provider.join("provider.wasm"), guest_wat).unwrap();
        fs::write(
            provider.join("provider.toml"),
            "kind = 'wasm'\ninterval = 60\ncapabilities = ['acme.echo']\n",
        )
        .unwrap();
        let mut window = crate::tests::open(dir.path());
        window.poll = Some(crate::poll);
        window.state.provider_options = Some(configured.provider_options);
        setup(&mut window.state, Arc::new(|| {}));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            window.frame(crate::tests::FRAME);
            if crate::tests::shows(&window, "echo-ok") {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Rune configured capability did not reach Wasm provider"
            );
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}
