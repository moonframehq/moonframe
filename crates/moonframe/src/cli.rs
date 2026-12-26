//! The command line every app on Moonframe takes: the window, `--check`,
//! `--catalogue`, and the `mod`, `app`, `init` and `bundle` commands.

use {
    crate::{app::MoonframeApp, backends::Backends, launch::Moonframe, packages, paths, profiles},
    gpui_kit::{
        AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
        component::{ActiveTheme as _, Root},
        point, px, size,
    },
    moonframe_core::{Chrome, Roots, Titlebar, Workspace},
    moonframe_providers::Capabilities,
    std::{
        fs,
        path::PathBuf,
        process::ExitCode,
        sync::{Arc, atomic::Ordering},
    },
};

// keep-sorted start
mod args;
mod early;
mod own_options;
// keep-sorted end

use args::{Command, parse_args, usage};
pub(crate) use {early::hand_over_if_running, own_options::OWN_OPTIONS};

/// Where Developer Mode's choice is kept, the profile's own.
fn developer_file(profile: Option<&str>) -> PathBuf {
    paths::state(profile).with_file_name(match profile {
        Some(profile) => format!("developer-{profile}"),
        None => "developer".to_owned(),
    })
}

/// Runs `run` with the stack views are read on: 8 MiB, the main thread's
/// on macOS and Linux. Windows gives its main thread 1 MiB, which a debug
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

/// Each problem loading `roots`, with what it is in.
pub(crate) fn problems(roots: Roots) -> Vec<(String, String)> {
    let workspace = crate::capabilities::open(roots.clone(), false, None);
    problems_in(&workspace, &roots)
}

fn problems_in(workspace: &Workspace, roots: &Roots) -> Vec<(String, String)> {
    problems_with(workspace, roots, &Capabilities::default())
}

fn problems_with(
    workspace: &Workspace,
    roots: &Roots,
    capabilities: &Capabilities,
) -> Vec<(String, String)> {
    let mut problems: Vec<(String, String)> = workspace
        .problems()
        .into_iter()
        .map(|(name, error)| (name.to_owned(), error.to_string()))
        .collect();
    problems.extend(
        moonframe_providers::check_with(roots, capabilities)
            .into_iter()
            .map(|(name, error)| (format!("provider {name}"), error.to_string())),
    );
    problems
}

/// Loads every module headlessly: what an agent runs after an edit. `own` is
/// the user's folder, none with `--no-user`.
fn check(
    roots: Roots,
    own: Option<PathBuf>,
    capabilities: Capabilities,
    host: crate::app_icons::Host,
) -> ExitCode {
    let workspace =
        crate::app_icons::noting(|| crate::capabilities::open(roots.clone(), false, None));
    let mut problems = problems_with(&workspace, &roots, &capabilities);
    problems.extend(crate::app_icons::missing(&roots, host.as_ref()));
    if let Some(own) = own {
        problems.extend(crate::kept::forgetful(
            &workspace,
            &roots,
            &own,
            &capabilities,
        ));
    }
    // What the open window hit drawing with its real state and data, which
    // this headless load cannot see.
    let seen = crate::live::seen(&roots);
    problems.extend(
        seen.problems
            .iter()
            .map(|problem| match problem.split_once(": ") {
                Some((name, error)) => (name.to_owned(), error.to_owned()),
                None => (problem.clone(), String::new()),
            }),
    );
    if seen.behind > 0 {
        eprintln!(
            "note: the open window has not reloaded the newest edit yet; run the check again"
        );
    }
    if problems.is_empty() {
        let mods = workspace.mod_names().collect::<Vec<_>>();
        let providers = moonframe_providers::names(&roots);
        let components: Vec<&str> = workspace
            .components()
            .iter()
            .map(|component| component.name.as_str())
            .collect();
        println!(
            "ok: {} (shell + {} mods: {}; {} providers: {}; {} components: {})",
            workspace.roots(),
            mods.len(),
            mods.join(", "),
            providers.len(),
            providers.join(", "),
            components.len(),
            components.join(", ")
        );
        if seen.windows > 0 {
            println!("ok: the open window draws it with its real state and data, without problems");
        }
        return ExitCode::SUCCESS;
    }
    for (name, error) in problems {
        eprintln!("{name}: {error}");
    }
    ExitCode::FAILURE
}

/// Prints the catalogue the `moonframe-components` skill is made of.
fn catalogue(roots: Roots) -> ExitCode {
    let workspace = crate::capabilities::open(roots, false, None);
    let components = workspace.components();
    let mut failed = false;
    for component in components {
        if let Err(error) = &component.preview {
            eprintln!("components/{}: {error}", component.path_name());
            failed = true;
        }
        if component.when.is_empty() {
            eprintln!(
                "components/{}: say `when` to use it, for the catalogue",
                component.path_name()
            );
            failed = true;
        }
    }
    if failed {
        return ExitCode::FAILURE;
    }
    print!("{}", moonframe_core::catalogue(components));
    ExitCode::SUCCESS
}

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

/// What `Moonframe::run` does.
pub(crate) fn main(mut launch: Moonframe) -> ExitCode {
    // An MCP server speaks on stdout: before anything else can print.
    if let Some(code) = crate::mcp::run_if_asked() {
        return code;
    }
    // The app's own options, before logging, the lock or any state: they
    // may choose where those go. The rest is Moonframe's to read.
    let argv = std::env::args().skip(1).collect();
    let (argv, agent_config) = match crate::launch::agent::parse_cli(argv) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        },
    };
    let argv = match crate::launch::take_options(&mut launch, argv) {
        Ok(argv) => argv,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        },
    };
    #[cfg(any(feature = "acp", feature = "chat"))]
    crate::mcp::offer();
    {
        use tracing_subscriber::{
            Layer as _, layer::SubscriberExt as _, util::SubscriberInitExt as _,
        };
        // `RUST_LOG` (else the app's filter) says what reaches stderr; the
        // app's own layers see every event and filter for themselves.
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(&launch.log));
        // An empty list of layers tells tracing its most verbose level is
        // OFF, which turns every event off, the perf log's included: add
        // the app's layers only when it has some.
        let layers = std::mem::take(&mut launch.log_layers);
        tracing_subscriber::registry()
            .with((!layers.is_empty()).then_some(layers))
            .with(crate::trace::layer())
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_filter(filter),
            )
            .init();
    }
    // The app's tokio runtime, else the one `run` is called in
    // (`#[tokio::main]`), for async providers and views.
    #[cfg(feature = "tokio")]
    if let Some(runtime) = launch
        .runtime
        .clone()
        .or_else(|| moonframe_providers::tokio::runtime::Handle::try_current().ok())
        && !moonframe_providers::set_runtime(runtime)
    {
        tracing::warn!(
            "a current-thread tokio runtime would never run beside the window; using one of Moonframe's own"
        );
    }
    let name = &launch.identity.name;
    if !packages::valid_name(name) {
        eprintln!("`{name}` cannot name an app: use a-z, 0-9, - and _");
        return ExitCode::from(2);
    }
    // Set already by an early `hand_over_if_running`: that one stands, so
    // it should name the same app.
    if let Err(asked) = crate::IDENTITY.set(launch.identity.clone())
        && let Some(set) = crate::IDENTITY.get()
        && (set.name != asked.name || set.id != asked.id)
    {
        tracing::warn!(
            "`hand_over_if_running` ran as {} ({}); this run is {} ({}) but keeps the first",
            set.name,
            set.id,
            asked.name,
            asked.id
        );
    }
    // Embedded miniapps wait for the cache, which the identity names.
    let unwritten = launch.entries.set_files_dir(paths::cache().join("entries"));
    if !unwritten.is_empty() {
        for error in unwritten {
            eprintln!("{error}");
        }
        return ExitCode::FAILURE;
    }
    if let Ok(dir) = std::env::current_dir() {
        // Terminals start here, and the explorer shows its project.
        moonframe_providers::set_launch_dir(&dir);
    }
    if let Some(resources) = paths::resources() {
        moonframe_providers::set_payload(&resources.join("payload"));
    }
    let host = launch.app.as_ref().filter(|_| launch.identity.hosted);
    if launch.identity.hosted && host.is_none() {
        eprintln!("{name}: the app names no folder: call `Moonframe::app_dir` or `embedded_app`");
        return ExitCode::from(2);
    }
    let args = match parse_args(argv, host, &launch.keep, launch.project.as_deref()) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", branded(usage()));
            return ExitCode::SUCCESS;
        },
        Err(message) => {
            eprintln!("{message}\n\n{}", branded(usage()));
            return ExitCode::from(2);
        },
    };
    if agent_config.is_some() && !args.opens_window() {
        eprintln!("{name}: --agent requires opening a window");
        return ExitCode::from(2);
    }
    if cfg!(feature = "studio")
        && let Some(Command::Init(words)) = &args.command
    {
        return crate::init::run(words);
    }
    // Packaging copies this executable, so hosts without developer tools
    // must be able to bundle themselves too.
    if !cfg!(feature = "sealed")
        && let Some(Command::Bundle(words)) = &args.command
    {
        return crate::bundle::run(&args.folders, words);
    }
    let folders = args.folders;
    let editable_entries = crate::agent_entries::selected(&launch.entries, folders.user.as_deref());
    paths::set_user_folder(folders.user.clone());
    let _ =
        crate::CRASH_DIR.set(paths::state(folders.profile.as_deref()).with_extension("crashes"));
    if cfg!(feature = "crash") {
        crate::crash::install(
            crate::crash_dir(),
            format!("{} {}", launch.identity.title, launch.identity.version),
        );
    }
    if cfg!(feature = "studio")
        && let Some(Command::Apps(words)) = &args.command
    {
        let Some(user) = &folders.user else {
            eprintln!(
                "{} app: profiles go in the user's folder; drop --no-user",
                paths::name()
            );
            return ExitCode::from(2);
        };
        return profiles::run(user, &folders.shipped(), words);
    }
    if let (Some(name), Some(user), None) = (&folders.profile, &folders.user, &folders.bundled)
        && !paths::profile(user, name).is_dir()
    {
        eprintln!(
            "{app}: no profile `{name}` in {}; `{app} app list` shows them, \
             `{app} app install` adds one",
            user.display(),
            app = paths::name(),
        );
        return ExitCode::from(2);
    }
    if let Some(Command::Config(words)) = &args.command {
        return crate::settings::config::run(&folders, words);
    }
    if let Some(Command::Panes(words)) = &args.command {
        // A window without the user's folder takes no requests.
        let Some(user) = &folders.user else {
            eprintln!(
                "{} pane: panes open in a window with the user's folder; drop --no-user",
                paths::name()
            );
            return ExitCode::from(2);
        };
        return crate::panes::run(user, folders.profile.as_deref(), &folders.title(), words);
    }
    if cfg!(feature = "studio")
        && let Some(Command::Packages(words)) = &args.command
    {
        if let [icon, rest @ ..] = words.as_slice()
            && icon == "icon"
        {
            return crate::plugin_icon::run(&folders, rest);
        }
        let Some(own) = folders.own() else {
            eprintln!(
                "{} mod: packages go in the user's folder; drop --no-user",
                paths::name()
            );
            return ExitCode::from(2);
        };
        return packages::run(
            &own,
            folders.known_shipped().as_deref(),
            &folders.bundled_plugins(),
            words,
        );
    }
    if cfg!(feature = "studio")
        && let Some(Command::History(words)) = &args.command
    {
        let paths = editable_entries
            .iter()
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>();
        return crate::history::run(&folders, &paths, words);
    }
    if cfg!(feature = "studio")
        && let Some(Command::Doctor(words)) = args.command
    {
        let entries = launch.entries.clone();
        let paths = editable_entries
            .iter()
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>();
        return on_a_view_stack(move || crate::doctor::run(&folders, &entries, &paths, &words));
    }
    if cfg!(feature = "studio")
        && let Some(Command::Mockup(words)) = args.command
    {
        let roots = launch.entries.apply(folders.roots());
        let own = folders.own();
        return on_a_view_stack(move || crate::mockup::run(&roots, own.as_deref(), &words));
    }
    if cfg!(feature = "studio")
        && let Some(Command::Variants(words)) = args.command
    {
        let roots = launch.entries.apply(folders.roots());
        // Each variant runs in the Developer Mode this run would.
        let release = args
            .release
            .or(crate::developer_choice(&developer_file(folders.profile.as_deref())).map(|on| !on))
            .unwrap_or_default();
        return crate::variants::run(&roots, folders.own().as_deref(), release, &words);
    }
    if args.check {
        let roots = launch.entries.apply(folders.roots());
        let own = folders.own();
        return on_a_view_stack(move || {
            check(roots, own, launch.providers.capabilities, launch.assets)
        });
    }
    if cfg!(feature = "studio") && args.catalogue {
        let roots = folders.roots();
        return on_a_view_stack(move || catalogue(roots));
    }

    crate::branch_bar::init(launch.identity.hosted, args.checkout.as_deref());

    // The user's folder, or the bundled app's profile in it, exists from
    // the first run, so it is watched and easy to find.
    if let Some(own) = folders.own()
        && let Err(error) = fs::create_dir_all(&own)
    {
        tracing::warn!("cannot create {}: {error}", own.display());
    }
    // Developer Mode (Components, Inspect Element, the Developer tools,
    // Reload Modules) is on until the user turns it off in the app menu,
    // in every build: changing the app as it runs is what Moonframe is
    // for. `--release` and `--dev` override the choice for this run. An
    // app that must never show the tools leaves out the `studio` feature.
    let developer_file = developer_file(folders.profile.as_deref());
    let chosen = crate::developer_choice(&developer_file).map(|on| !on);
    let _ = crate::DEVELOPER_FILE.set(developer_file);
    crate::RELEASE.store(
        args.release.or(chosen).unwrap_or_default(),
        Ordering::Relaxed,
    );
    let _ = crate::TITLE.set(crate::variants::title(folders.title()));
    #[cfg(feature = "updates")]
    {
        let _ = crate::update::SOURCE.set(folders.updates());
        crate::update::load_beta(folders.profile.as_deref());
    }
    crate::dock::set_name(&crate::title());
    tracing::info!(
        "starting {} ({}{}) on {}",
        crate::title(),
        folders.app_id(),
        if crate::release() {
            ", release"
        } else {
            ""
        },
        folders.roots()
    );
    let icon = folders.icon();
    let background = args.background;
    crate::BACKGROUND.store(background, Ordering::Relaxed);
    crate::PREVIEW_ONLY.store(args.preview_only, Ordering::Relaxed);
    let _ = crate::RUNNING_ID.set(folders.app_id());
    if let Some(installed) = folders.installed() {
        moonframe_providers::set_installed(installed);
    }
    let hints = std::mem::take(&mut launch.agent);
    let mut editable = folders.editable(hints.guide, hints.check);
    crate::agent_entries::append(&mut editable, &editable_entries);
    moonframe_providers::set_editable(editable);
    moonframe_providers::set_entries(launch.entries.clone());
    if let Some(profile) = &folders.profile {
        moonframe_providers::set_profile(profile);
    }
    let component = args.component.filter(|_| !crate::release());
    let (natives, views) = (launch.natives, launch.views);
    let panel = launch.panel.take();
    // Where the main window was, read before the window opens; only with
    // the user's folder, as the rest of what the app keeps.
    let placement = folders
        .user
        .as_ref()
        .filter(|_| !crate::variants::running())
        .map(|_| {
            let path = crate::placement::file(folders.profile.as_deref());
            let saved = crate::placement::load(&path);
            (path, saved)
        });
    // Links on the command line (Windows hands one to the app this way).
    let links = args.links;
    // An app that runs once: a second launch hands over and quits (unless
    // it did so already, early: `Moonframe::hand_over_if_running`).
    if launch.single_instance
        && agent_config.is_none()
        && let Some(user) = &folders.user
        && let Some(code) =
            crate::instance::claim_or_hand_over(user, folders.profile.as_deref(), links.clone())
    {
        return code;
    }
    if let Some(config) = agent_config
        && launch.capture.is_none()
    {
        match crate::launch::agent::attach(config) {
            Ok(agent) => launch.capture = Some(crate::launch::InitialCapture::Agent(agent)),
            Err(message) => {
                eprintln!("{name}: {message}");
                return ExitCode::from(2);
            },
        }
    }
    let application =
        gpui_kit::application().with_assets(crate::assets::Assets::new(launch.assets));
    crate::app::links::listen(&application, folders.schemes());
    crate::app::links::opened(links);
    crate::panel::listen(&application);
    application.run(move |cx| {
        crate::app::list_fonts_ahead(cx);
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        crate::signals::listen(cx);
        crate::variants::start(cx);
        crate::host_menus::install(&[], cx);
        // A panel app has no Dock icon, from before its window opens.
        if let Some(owner) = &panel {
            crate::panel::start(owner, cx);
        }
        let panel = crate::panel::on();
        cx.on_action(|_: &crate::actions::Quit, cx| crate::app::guard::quit(cx));
        cx.on_window_closed(|cx, id| {
            crate::video::window_closed(id);
            if cx.windows().is_empty() {
                crate::app::guard::last_window_closed(cx);
            }
        })
        .detach();

        // Each mod's state and the topics come back from the last run:
        // from herdr-core when it runs here, else SQLite, each profile
        // its own. Only with the user's folder: `--no-user` runs
        // (checks, screenshots) start fresh and keep nothing.
        // A variant run (`moonframe variants`) keeps nothing, and its
        // terminals are its own shells, never the app's kept ones.
        let namespace = paths::namespace(folders.profile.as_deref());
        let backends = Arc::new(if crate::variants::running() {
            Backends::local(&namespace)
        } else {
            Backends::for_app(&namespace)
        });
        let persist = folders
            .user
            .as_ref()
            .filter(|_| !crate::variants::running())
            .and_then(|_| crate::persist::open(&backends, folders.profile.as_deref()));
        // The shell says what window it wants, so it loads first.
        let mut workspace = crate::capabilities::open_for_window(
            launch.entries.apply(folders.roots()),
            cx.theme().is_dark(),
            persist,
        );
        workspace.set_visible_mods_only(launch.visible_mods_only);
        workspace.set_host("renderer", moonframe_core::Data::from("gpui"));
        if let Some(report) = &launch.providers.on_entry_status {
            workspace.on_entry_status(report.clone());
        }
        if let Some(report) = &launch.view_diagnostics {
            workspace.on_view_diagnostic(report.clone());
        }
        workspace.share_views(launch.entries.clone());
        let mut provider_options = launch.providers.clone();
        provider_options.state_dir = folders
            .user
            .as_ref()
            .map(|_| paths::state(folders.profile.as_deref()).with_file_name("entry-providers"));
        // The hosts mods granted providers' `http`, kept beside them, and
        // the capabilities turned off as packages were installed.
        if folders.user.is_some() {
            provider_options.http_grants = moonframe_providers::HttpGrants::open(
                paths::state(folders.profile.as_deref()).with_file_name("http-grants.json"),
            );
        }
        if let Some(own) = folders.own() {
            provider_options.capability_choices =
                moonframe_providers::CapabilityChoices::in_folder(&own)
                    .with_packages(packages::package_folders(&own));
            // Providers' `storage`, and `secrets` where there is no keyring.
            provider_options.data_dir =
                Some(paths::state(folders.profile.as_deref()).with_file_name("provider-data"));
        }
        let chrome = workspace.chrome();
        // Before the providers start: a window asks for its days at once.
        #[cfg(feature = "connections")]
        {
            crate::connection_access::tell_parts_apart(&folders, &launch.entries);
            crate::connection_access::serve(launch.windows.clone(), cx);
        }
        // What every main window shares: the providers first.
        crate::app::Hub::install(
            &workspace,
            natives,
            crate::app::Launch {
                entries: launch.entries.clone(),
                view_diagnostics: launch.view_diagnostics.clone(),
                providers: provider_options,
                folders: folders.clone(),
                backends: backends.clone(),
                views: views.clone(),
                chrome,
                windows: launch.windows.clone(),
            },
            cx,
        );
        #[cfg(any(feature = "acp", feature = "chat"))]
        crate::agent_access::listen(launch.windows.clone());
        // A panel hangs under its item: no place to remember.
        let placement =
            placement.filter(|_| chrome.remember != moonframe_core::Remember::Never && !panel);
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
        let cell =
            crate::variants::place(cx.primary_display().map(|display| display.visible_bounds()));
        let (window_bounds, display_id) = match cell {
            Some(cell) => (WindowBounds::Windowed(cell), None),
            None => placement
                .as_ref()
                .and_then(|(_, saved)| crate::placement::reopen(saved.as_ref()?, least, cx))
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
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            display_id,
            window_min_size: Some(size(px(smallest.0), px(smallest.1))),
            app_id: Some(crate::app_id()),
            focus: !background && !panel,
            show: !panel && !crate::variants::hidden(),
            ..framed(chrome)
        };
        #[cfg(feature = "profiler")]
        let options = crate::frame_log::window_options(options);
        crate::opening::window(
            options,
            move |window, cx| {
                if panel {
                    crate::panel::attach(window, cx);
                }
                let view = cx.new(|cx| {
                    let mut app = MoonframeApp::new(
                        workspace,
                        chrome,
                        folders.clone(),
                        backends,
                        views,
                        window,
                        cx,
                    );
                    if let Some(name) = &component {
                        app.show_component(name, cx);
                    }
                    app
                });
                let kept = placement.map(|(path, _)| path);
                let view = cx.new(|cx| {
                    let mut main = crate::app::MainWindow::new(view, kept, window, cx);
                    if let Some(capture) = launch.capture {
                        main.install_capture(capture, cx);
                    }
                    main
                });
                cx.new(|cx| Root::new(view, window, cx))
            },
            move |opened, cx| {
                if let Err(error) = opened {
                    eprintln!("{}: unable to open a window: {error}", paths::name());
                    cx.quit();
                }
                if !background && !panel {
                    cx.activate(true);
                }
                // After the window: nothing waits for it, and it takes a while.
                if let Err(problem) = crate::dock::set_icon(icon.as_deref()) {
                    tracing::warn!("{problem}");
                }
            },
            cx,
        );
    });
    ExitCode::SUCCESS
}

/// `text` for this app: its command and folders by its own name.
pub(crate) fn branded(text: &str) -> String {
    let name = paths::name();
    if name == "moonframe" {
        return text.to_owned();
    }
    text.replace("Usage: moonframe", &format!("Usage: {name}"))
        .replace("moonframe: a window", &format!("{name}: a window"))
        .replace("       moonframe ", &format!("       {name} "))
        .replace("`moonframe ", &format!("`{name} "))
        .replace("config/moonframe", &format!("config/{name}"))
        .replace("cache/moonframe", &format!("cache/{name}"))
}
