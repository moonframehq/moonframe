//! Opening the one window: everything read on a worker, then drawn.

use {
    super::{
        Place, Problem,
        activation::Woken,
        instance::Instance,
        problem::{self, heading},
        refuse_providers, saving,
    },
    crate::{
        Identity,
        app::{Hub, Launch, MainWindow, MoonframeApp},
        backends::Backends,
        cli::{self, Ahead},
        launch::Moonframe,
        paths::{self, Folders},
        placement::Saved,
    },
    futures::{
        StreamExt as _,
        channel::{mpsc, oneshot},
    },
    gpui_kit::{
        AnyWindowHandle, App, AppContext as _, KeyBinding, Menu, MenuItem, NoAction, PromptLevel,
        WindowOptions, component::Root,
    },
    moonframe_core::{Persist, entries::Entries},
    moonframe_providers::Natives,
    moonframe_store::durable::DurablePersist,
    std::{
        path::PathBuf,
        process::ExitCode,
        sync::{Arc, OnceLock, atomic::Ordering},
    },
};

/// What `prepare` says of the app as it learns it, on a worker.
pub struct Opening {
    woken: Woken,
    claimed: OnceLock<(Place, Arc<Instance>)>,
}

/// An app ready to show: its content checked, its lock held, its store open.
pub struct Started {
    /// Its profile, `player-<uuid>`, as its manifest names it.
    pub profile: String,
    /// Its bundle identifier.
    pub app_id: String,
    pub persist: DurablePersist,
}

impl Opening {
    fn new(woken: Woken) -> Self {
        Self {
            woken,
            claimed: OnceLock::new(),
        }
    }

    /// Calls the app `title`, in its menus, its windows and any problem from
    /// here on, and `version` in its About. Before anything else of it.
    pub fn named(&self, title: &str, version: &str) {
        let _ = crate::TITLE.set(title.to_owned());
        let identity = Identity {
            title: title.to_owned(),
            version: version.to_owned(),
            updates: None,
            ..Identity::starter()
        };
        if crate::IDENTITY.set(identity).is_err() {
            tracing::warn!("the app was named too late for its About");
        }
    }

    /// Makes this the one process with the records in `place`, until it ends;
    /// false when another has them, which was asked to come forward.
    pub fn claim(&self, place: &Place) -> Result<bool, Problem> {
        let Some(instance) = Instance::claim(place, self.woken.clone())? else {
            return Ok(false);
        };
        let _ = self.claimed.set((place.clone(), instance));
        Ok(true)
    }
}

/// The layers of the app `profile` packaged beside the executable, without
/// anyone's own folder.
pub(super) fn folders(profile: &str) -> Result<Folders, Problem> {
    let bundled = paths::bundled().filter(|bundled| bundled.name == profile);
    let (Some(resources), Some(bundled)) = (paths::resources(), bundled) else {
        return Err(Problem::new(
            "Parts of it are missing. Get a new copy of it, and open that.",
        ));
    };
    Ok(Folders {
        builtin: resources.join("app"),
        host: None,
        user: None,
        profile: Some(profile.to_owned()),
        bundled: Some(bundled),
    })
}

/// All the window needs, read.
struct Ready {
    ahead: Option<Ahead>,
    folders: Folders,
    icon: Option<Vec<u8>>,
    persist: DurablePersist,
    placement: (PathBuf, Option<Saved>),
}

type Read = Result<Option<Ready>, Problem>;

fn read(
    opening: &Opening,
    entries: &Entries,
    providers: &moonframe_providers::ProviderOptions,
    prepare: impl FnOnce(&Opening) -> Result<Option<Started>, Problem>,
) -> Read {
    let Some(started) = prepare(opening)? else {
        return Ok(None);
    };
    let Some((place, _)) = opening.claimed.get() else {
        return Err(Problem::new("It did not make sure that it runs only once."));
    };
    let folders = folders(&started.profile)?;
    refuse_providers(&entries.apply(folders.roots()), entries)?;
    let _ = crate::RUNNING_ID.set(started.app_id);
    let window = place.window();
    let saved = crate::placement::load(&window);
    let reading = cli::read_ahead(entries, providers, &folders);
    Ok(Some(Ready {
        ahead: reading.and_then(|reading| reading.join().ok()),
        icon: folders.icon().and_then(|icon| std::fs::read(icon).ok()),
        folders,
        persist: started.persist,
        placement: (window, saved),
    }))
}

/// What the app is called until its content says so: what it is as a file.
fn file_title() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.ancestors().find(|folder| {
        folder
            .extension()
            .is_some_and(|extension| extension == "app")
    })?;
    Some(app.file_stem()?.to_string_lossy().into_owned())
}

pub(super) fn run(
    mut launch: Moonframe,
    background: bool,
    prepare: impl FnOnce(&Opening) -> Result<Option<Started>, Problem> + Send + 'static,
) -> ExitCode {
    cli::log(&mut launch);
    crate::BACKGROUND.store(background, Ordering::Relaxed);
    crate::RELEASE.store(true, Ordering::Relaxed);
    let (wake, woken) = mpsc::unbounded();
    let opening = Arc::new(Opening::new(Arc::new(move || {
        let _ = wake.unbounded_send(());
    })));
    let (sender, ready) = oneshot::channel();
    let reading = {
        let (opening, entries) = (opening.clone(), launch.entries.clone());
        let providers = launch.providers.clone();
        std::thread::Builder::new()
            .name("open".to_owned())
            // Luau nests as deep here as on the main thread.
            .stack_size(8 << 20)
            .spawn(move || {
                let _ = sender.send(read(&opening, &entries, &providers, prepare));
            })
    };
    if let Err(error) = reading {
        tracing::error!("no thread to open the app on: {error}");
    }
    let assets = crate::assets::Assets::new(launch.assets.take());
    let application = gpui_kit::application().with_assets(assets);
    application.run(move |cx| {
        crate::app::list_fonts_ahead(cx);
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        // Its look is its own: no themes to pick.
        cx.bind_keys([KeyBinding::new(
            "cmd-k cmd-t",
            NoAction,
            Some("MoonframeApp"),
        )]);
        crate::signals::listen(cx);
        cx.on_action(|_: &crate::actions::Quit, cx| crate::app::guard::quit(cx));
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            // The thread has gone without a word, or never was.
            let lost = || Err(Problem::new("It stopped unexpectedly as it opened."));
            let ready = ready.await.unwrap_or_else(|_| lost());
            cx.update(|cx| match ready {
                Ok(None) => cx.quit(),
                Ok(Some(ready)) => show(ready, launch, opening, woken, cx),
                Err(problem) => fail(problem, opening, woken, cx),
            });
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// Shows why the app cannot open. The process then ends as having failed,
/// which AppKit's own way out would not say.
fn fail(problem: Problem, opening: Arc<Opening>, woken: mpsc::UnboundedReceiver<()>, cx: &mut App) {
    if let Some(title) = file_title() {
        let _ = crate::TITLE.set(title);
    }
    let problem = problem.shown();
    eprintln!("{}: {}", heading(), problem.message);
    if let Some(fix) = &problem.fix {
        eprintln!("{fix}");
    }
    cx.on_app_quit(|_| async { std::process::exit(1) }).detach();
    cx.set_menus(menus());
    let opened = |window: gpui_kit::Result<_>, cx: &mut App| match window {
        Ok(window) => come_forward_when(woken, opening, AnyWindowHandle::from(window), cx),
        Err(error) => {
            tracing::error!("no window to say so in: {error}");
            cx.quit();
        },
    };
    problem::show(problem, opened, cx);
}

/// What an app that is its one window has in the menu bar: no other window,
/// theme or plugin to open.
fn menus() -> Vec<Menu> {
    let title = crate::title();
    let mut bar = vec![Menu::new(title.clone()).items([
        MenuItem::action(format!("About {title}"), crate::actions::AboutApp),
        MenuItem::separator(),
        MenuItem::action(format!("Quit {title}"), crate::actions::Quit),
    ])];
    crate::edit_menu::place(&mut bar, Vec::new());
    bar
}

fn show(
    ready: Ready,
    launch: Moonframe,
    opening: Arc<Opening>,
    woken: mpsc::UnboundedReceiver<()>,
    cx: &mut App,
) {
    let Ready {
        ahead,
        folders,
        icon,
        persist,
        placement: (place, saved),
    } = ready;
    crate::dock::set_name(&crate::title());
    if let Some(icon) = icon
        && let Err(problem) = crate::dock::show_icon(&icon)
    {
        tracing::warn!("{problem}");
    }
    let handle = persist.handle();
    let persist: Box<dyn Persist> = Box::new(persist);
    let (workspace, found) = cli::load(
        ahead,
        &launch.entries,
        &launch.providers,
        launch.visible_mods_only,
        launch.view_diagnostics.as_ref(),
        &folders,
        Some(persist),
        cx,
    );
    if let Some(problem) = unloaded(&workspace) {
        return fail(problem, opening, woken, cx);
    }
    crate::host_menus::set(std::rc::Rc::new(|_| menus()));
    let chrome = workspace.chrome();
    let backends = Arc::new(Backends::local(&paths::namespace(
        folders.profile.as_deref(),
    )));
    Hub::install_found(
        &workspace,
        Natives::default(),
        Launch {
            entries: launch.entries,
            view_diagnostics: launch.view_diagnostics,
            providers: launch.providers,
            folders: folders.clone(),
            backends: backends.clone(),
            views: launch.views.clone(),
            chrome,
            windows: launch.windows,
        },
        found,
        cx,
    );
    let options = WindowOptions {
        focus: !crate::background(),
        ..cli::placed(chrome, saved.as_ref(), cx)
    };
    let views = launch.views;
    crate::opening::window(
        options,
        move |window, cx| {
            let app = cx.new(|cx| {
                MoonframeApp::new(workspace, chrome, folders, backends, views, window, cx)
            });
            saving::watch(handle, app.clone(), window.window_handle(), cx);
            let main = cx.new(|cx| MainWindow::new(app, Some(place), window, cx));
            cx.new(|cx| Root::new(main, window, cx))
        },
        move |window, cx| match window {
            Ok(window) => {
                let window = AnyWindowHandle::from(window);
                if !crate::background() {
                    cx.activate(true);
                }
                come_forward_when(woken, opening, window, cx);
            },
            Err(error) => fail(
                Problem::new(format!("No window could be opened: {error}.")),
                opening,
                mpsc::unbounded().1,
                cx,
            ),
        },
        cx,
    );
}

/// Why the window cannot be shown, if its files did not load.
pub(crate) fn unloaded(workspace: &moonframe_core::Workspace) -> Option<Problem> {
    let (_, error) = workspace.problems().into_iter().next()?;
    let error = error.to_string();
    tracing::error!("{error}");
    // Its first line, without the lists and traces meant for who writes one.
    let line = error.lines().next().unwrap_or_default();
    let line = line.split("; there are:").next().unwrap_or_default();
    Some(
        Problem::new(format!("Its window does not work: {line}.")).with_fix(Some(
            "Ask who made it for a new copy. What you saved in it is kept.",
        )),
    )
}

/// Brings `window` forward each time the app is opened again.
fn come_forward_when(
    mut woken: mpsc::UnboundedReceiver<()>,
    opening: Arc<Opening>,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    if let Some((_, instance)) = opening.claimed.get().cloned() {
        // A launch from here on waits for the lock, and opens the app anew.
        let leaving = instance.clone();
        cx.on_app_quit(move |_| {
            leaving.leave();
            async {}
        })
        .detach();
        say_if_deaf(instance, window, cx);
    }
    cx.spawn(async move |cx| {
        while woken.next().await.is_some() {
            while woken.try_recv().is_ok() {}
            let forward = window.update(cx, |_, window, cx| {
                cx.activate(true);
                window.activate_window();
            });
            if forward.is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Says that opening the app again will not bring it forward, if it cannot
/// hear of that, until it can or the person goes on without.
fn say_if_deaf(instance: Arc<Instance>, window: AnyWindowHandle, cx: &mut App) {
    let Some(mut reason) = instance.deaf() else {
        return;
    };
    cx.spawn(async move |cx| {
        loop {
            let asked = window.update(cx, |_, window, cx| {
                window.prompt(
                    PromptLevel::Warning,
                    "Opening this app again will not bring it forward",
                    Some(&format!(
                        "“{}” cannot hear that it was opened again: {reason}. Everything else \
                         works.",
                        crate::title()
                    )),
                    &["Try Again", "Continue"],
                    cx,
                )
            });
            let Ok(answer) = asked else {
                return;
            };
            if answer.await != Ok(0) {
                return;
            }
            let trying = instance.clone();
            let still = cx.background_spawn(async move { trying.listen_again() });
            match still.await {
                Some(again) => reason = again,
                None => return,
            }
        }
    })
    .detach();
}
