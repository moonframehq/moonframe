//! The command line every app on Moonframe takes: the window, `--check`,
//! `--catalogue`, and the `mod`, `app`, `init` and `bundle` commands.

use {
    crate::{app::MoonframeApp, backends::Backends, launch::Moonframe, packages, paths, profiles},
    gpui_kit::{AppContext as _, Styled as _, WindowOptions, component::Root},
    moonframe_core::{Roots, Workspace},
    moonframe_providers::Capabilities,
    std::{
        path::PathBuf,
        process::ExitCode,
        sync::{Arc, atomic::Ordering},
    },
};

// keep-sorted start
mod args;
mod early;
mod own_options;
mod start;
mod window;
// keep-sorted end

use args::{Command, parse_args, usage};
pub(crate) use {
    early::hand_over_if_running,
    own_options::OWN_OPTIONS,
    window::{framed, placed},
};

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

/// What `Moonframe::run` does.
pub(crate) fn main(mut launch: Moonframe) -> ExitCode {
    moonframe_core::perf::startup::mark("main_start");
    #[cfg(feature = "env")]
    if let Some(code) = moonframe_env::git_signer() {
        return code;
    }
    #[cfg(all(unix, feature = "chat"))]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "workflow")
    {
        return moonframe_chat::workflow::run(std::env::args().skip(2));
    }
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
    start::log(&mut launch);
    #[cfg(feature = "tokio")]
    start::use_runtime(&launch);
    let name = &launch.identity.name;
    if let Err(code) = start::take_name(&launch) {
        return code;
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
    packages::needs::runs(&folders);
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
        if let [index, rest @ ..] = words.as_slice()
            && index == "index"
        {
            return crate::plugin_index::run(&folders, rest);
        }
        if let [test, rest @ ..] = words.as_slice()
            && test == "test"
        {
            let (folders, rest) = (folders.clone(), rest.to_vec());
            return on_a_view_stack(move || crate::plugin_tests::run(&folders, &rest));
        }
        let Some(own) = folders.own() else {
            eprintln!(
                "{} mod: packages go in the user's folder; drop --no-user",
                paths::name()
            );
            return ExitCode::from(2);
        };
        let mut command = words
            .iter()
            .map(String::as_str)
            .filter(|word| !matches!(*word, "--yes" | "-y"));
        let removal = match (command.next(), command.next(), command.next()) {
            (Some("remove" | "uninstall"), Some(name), None) => {
                Some(packages::plugins::Removal::new(&own, name))
            },
            _ => None,
        };
        let done = packages::run(
            &own,
            folders.known_shipped().as_deref(),
            &folders.bundled_plugins(),
            &folders.plugins_on(),
            words,
        );
        if done == ExitCode::SUCCESS
            && let Some(removal) = removal
        {
            match removal.and_then(|removed| removed.gone(&own, &folders)) {
                Ok(gone) => crate::browser::to_sign_out(folders.profile.as_deref(), &gone),
                Err(error) => eprintln!("Browser profiles were left unchanged: {error}"),
            }
        }
        return done;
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
    #[cfg(all(feature = "replay", target_os = "macos"))]
    if let Some(Command::Replay(words)) = args.command {
        let roots = launch.entries.apply(folders.roots());
        let chat = moonframe_providers::chat_settings(&roots, &launch.providers.capabilities);
        return on_a_view_stack(move || {
            crate::replay::run(&folders, chat.unwrap_or_default(), &words)
        });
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

    start::settle(&folders, args.release);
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
    let launcher = launch.launcher.take();
    let placement = window::last_place(&folders);
    // Links on the command line (Windows hands one to the app this way).
    let links = args.links;
    // An app that runs once: a second launch hands over and quits (unless
    // it did so already, early: `Moonframe::hand_over_if_running`).
    if (launch.single_instance || folders.single_instance())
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
    let ahead = window::read_ahead(&launch.entries, &launch.providers, &folders);
    moonframe_core::perf::startup::mark("gpui_application_new");
    let application =
        gpui_kit::application().with_assets(crate::assets::Assets::new(launch.assets));
    let application = crate::launcher::windowing(application, launcher.is_some());
    crate::app::links::listen(&application, folders.schemes());
    crate::app::links::opened(links);
    crate::panel::listen(&application);
    moonframe_core::perf::startup::mark("gpui_application_run");
    application.run(move |cx| {
        crate::app::list_fonts_ahead(cx);
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        crate::signals::listen(cx);
        crate::variants::start(cx);
        // A panel app has no Dock icon, from before its window opens.
        if let Some(owner) = &panel {
            crate::panel::start(owner, cx);
        }
        if let Some(keys) = &launcher {
            crate::launcher::start(keys, cx);
        }
        let panel = crate::panel::on();
        cx.on_action(|_: &crate::actions::Quit, cx| crate::app::guard::quit(cx));
        cx.on_window_closed(|cx, id| {
            crate::video::window_closed(id);
            crate::machine::window_closed(id);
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
        // An installed launcher's window opens with no main one.
        let started = (!panel
            && component.is_none()
            && launch.capture.is_none()
            && !crate::launcher::on()
            && !crate::variants::running())
        .then(crate::app::links::started_by)
        .flatten()
        .map(|started| (started, folders.clone()));
        window::once_read(ahead, started, cx, move |ahead, started_by, cx| {
            // The shell says what window it wants, so it loads first.
            let (workspace, found) = window::load(
                ahead,
                &launch.entries,
                &launch.providers,
                launch.visible_mods_only,
                launch.view_diagnostics.as_ref(),
                &folders,
                persist,
                cx,
            );
            let provider_options = window::provider_options(&launch.providers, &folders);
            let chrome = workspace.chrome();
            // Before the providers start: a window asks for its days at once.
            #[cfg(feature = "env")]
            crate::signing_dialog::install(cx);
            #[cfg(feature = "connections")]
            {
                crate::connection_access::tell_parts_apart(&folders, &launch.entries);
                crate::connection_access::serve(launch.windows.clone(), cx);
            }
            // What every main window shares: the providers first.
            crate::app::Hub::install_found(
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
                found,
                cx,
            );
            #[cfg(any(feature = "acp", feature = "chat"))]
            crate::agent_access::listen(launch.windows.clone(), &folders);
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            let simple = folders.profile.as_deref() == Some("simple");
            let opened = move |opened: gpui_kit::Result<()>, cx: &mut gpui_kit::App| {
                #[cfg(all(target_os = "linux", target_env = "gnu"))]
                if simple && opened.is_ok() {
                    cx.background_spawn(async { start::release_startup_memory() })
                        .detach();
                }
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
            };
            let start = crate::app::Start {
                workspace,
                chrome,
                folders,
                backends,
                views,
            };
            let start = match started_by {
                Some((link, installed)) => {
                    let Some(start) = crate::app::start_away(start, &installed, opened.clone(), cx)
                    else {
                        return;
                    };
                    // Its mod is gone: the shell hears the link and says so.
                    crate::app::links::opened(vec![link]);
                    *start
                },
                None => start,
            };
            let crate::app::Start {
                workspace,
                chrome,
                folders,
                backends,
                views,
            } = start;
            // A panel hangs under its item: no place to remember.
            let placement =
                placement.filter(|_| chrome.remember != moonframe_core::Remember::Never && !panel);
            let saved = placement.as_ref().and_then(|(_, saved)| saved.as_ref());
            let options = WindowOptions {
                focus: !background && !panel,
                show: !panel && !crate::variants::hidden(),
                ..placed(chrome, saved, cx)
            };
            let options = crate::launcher::options(options);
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
                            app.show_component_loaded(name, cx);
                        }
                        app
                    });
                    #[cfg(all(feature = "replay", target_os = "macos"))]
                    crate::replay::start(&view, folders.own(), window, cx);
                    let kept = placement.map(|(path, _)| path);
                    let view = cx.new(|cx| {
                        let mut main = crate::app::MainWindow::new(view, kept, window, cx);
                        if let Some(capture) = launch.capture {
                            main.install_capture(capture, cx);
                        }
                        main
                    });
                    cx.new(|cx| {
                        let root = Root::new(view, window, cx);
                        if crate::launcher::on() {
                            crate::launcher::follow(window, cx);
                            root.bg(gpui_kit::transparent_black())
                        } else {
                            root
                        }
                    })
                },
                move |window, cx| opened(window.map(|_| ()), cx),
                cx,
            );
        });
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
