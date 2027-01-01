//! The app menu's Plugins…: the reviewed plugins made for this app, and the
//! ones installed, to install, remove, and turn on or off. The host owns
//! this window, not a mod, so a plugin cannot install another. What needs a
//! yes in the terminal (`moonframe mod install`) needs one here too.

use {
    crate::{
        actions::Dismiss,
        app::MoonframeApp,
        packages::plugins,
        paths::Folders,
        window_bar::{self, WindowBar},
    },
    futures::{
        StreamExt as _,
        channel::{mpsc, oneshot},
    },
    gpui_kit::{
        component::{
            ActiveTheme as _, Disableable as _, Icon, Root, Sizable as _,
            button::{Button, ButtonCustomVariant, ButtonVariants as _},
            input::{Input, InputEvent, InputState},
            menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
            spinner::Spinner,
            switch::Switch,
            tooltip::Tooltip,
        },
        prelude::FluentBuilder as _,
        *,
    },
    plugins::{Ask, Listing, Plugin, Rival},
    std::path::PathBuf,
};

// keep-sorted start
pub(crate) mod asks;
mod page;
mod repositories;
mod rivals;
mod source;
mod space;
pub(crate) mod tile;
mod updates;
mod view;
// keep-sorted end

pub(crate) use page::EXTRA;

/// The reviewed list, as far as it has arrived.
enum Listed {
    Loading,
    Ready(Vec<Listing>),
    Failed(String),
}

/// What waits for the user's yes, over the list.
enum Question {
    /// A plugin asks to do these; `answer` lets its install go on, and
    /// dropped, declines.
    Install {
        title: String,
        /// Where it comes from, if it is not from the reviewed list.
        unreviewed: Option<String>,
        asks: Vec<Ask>,
        answer: std::sync::mpsc::Sender<bool>,
    },
    /// The address of a repository to install from, being typed.
    Add,
    /// Others that are on do the job of the one turning on; dropped, `answer`
    /// leaves things as they were.
    Rivals {
        title: String,
        rivals: Vec<Rival>,
        answer: std::sync::mpsc::Sender<rivals::Choice>,
    },
    Remove {
        id: String,
        title: String,
        link: bool,
    },
    RemoveRepository {
        id: String,
        name: String,
    },
}

/// A plugin being changed.
struct Busy {
    id: String,
    title: String,
    /// It is installed, and another version takes its place.
    updating: bool,
}

/// What a plugin's change asks from its thread.
enum Asked {
    Install(Vec<Ask>, std::sync::mpsc::Sender<bool>),
    Rivals(Vec<Rival>, std::sync::mpsc::Sender<rivals::Choice>),
}
/// What is installed, and the pictures it brings.
type Read = (Vec<Plugin>, tile::Named);

#[cfg(feature = "mcp-servers")]
pub(crate) struct CatalogsImported;

#[cfg(feature = "mcp-servers")]
impl Global for CatalogsImported {}

pub(crate) struct PluginsWindow {
    folders: Folders,
    /// A list to read instead of the published one.
    list: Option<PathBuf>,
    /// The folder plugins go in; none with `--no-user`.
    own: Option<PathBuf>,
    /// Optional plugins shipped with this app, read from disk.
    bundled: Vec<Listing>,
    /// The repositories of plugins the user added.
    repositories: repositories::Repositories,
    catalogs_pending: bool,
    listed: Listed,
    installed: Vec<Plugin>,
    /// Whether that was read once. Nothing changes before: a read started
    /// before a change must not show after it.
    read: bool,
    pictures: tile::Pictures,
    updates: updates::Updates,
    /// What each is made of, and how much it takes.
    spaces: space::Spaces,
    /// Hears the app draw, while a running plugin has no picture yet.
    waiting: Option<Subscription>,
    /// How many reads and changes were started: of what they read, only the
    /// last shows.
    reads: usize,
    /// An agent, or an update, changed the plugins during the one going on here.
    behind: bool,
    /// The plugin being changed: one at a time.
    busy: Option<Busy>,
    question: Option<Question>,
    /// How far what a question lists is scrolled.
    asks_scroll: ScrollHandle,
    /// Why the last change failed.
    problem: Option<String>,
    search: Entity<InputState>,
    /// The repository typed in [`Question::Add`], and the text refused last,
    /// with why: shown until the field holds another.
    address: Entity<InputState>,
    refused: Option<(String, String)>,
    /// The app whose mods draw the plugins' settings.
    app: Option<WeakEntity<MoonframeApp>>,
    /// The plugin whose settings show instead of the list.
    page: page::Page,
    /// The app's windows have a bar that names them.
    barred: bool,
    /// Settings holds this, with a bar of its own.
    within: bool,
    focus: FocusHandle,
    _heard: Vec<Subscription>,
}

impl PluginsWindow {
    /// Puts the keys back in the search.
    fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    /// Opens a window of its own for it, where Settings does not hold it, on the plugins in `list` if one is named; `then` gets the handle to raise it.
    #[cfg_attr(
        all(feature = "connections", not(all(test, unix, feature = "markdown"))),
        allow(dead_code)
    )]
    pub(crate) fn open(
        app: Option<Entity<MoonframeApp>>,
        folders: Folders,
        list: Option<PathBuf>,
        then: impl FnOnce(Option<WindowHandle<Root>>, &mut App) + 'static,
        cx: &mut App,
    ) {
        const WIDTH: f32 = 720.;
        const HEIGHT: f32 = 560.;
        let bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
        let options = WindowOptions {
            focus: !crate::background(),
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(360.))),
            app_id: Some(crate::app_id()),
            ..Default::default()
        };
        let barred = app.as_ref().is_some_and(|app| app.read(cx).bars_windows());
        let options = window_bar::framed("Plugins", barred, options);
        crate::opening::window(
            options,
            |window, cx| {
                let view = cx.new(|cx| Self::new(app, folders, list, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            },
            |opened, cx| {
                let opened = opened
                    .inspect_err(|error| tracing::warn!("cannot open the plugins window: {error}"));
                then(opened.ok(), cx);
            },
            cx,
        );
    }

    pub(crate) fn new(
        app: Option<Entity<MoonframeApp>>,
        folders: Folders,
        list: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let barred = app.as_ref().is_some_and(|app| app.read(cx).bars_windows());
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search plugins"));
        search.update(cx, |search, cx| search.focus(window, cx));
        let changes = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if this.page.plugin.is_none()
                    && !search.read(cx).value().trim().is_empty()
                    && this.page.showing.as_deref() == Some(EXTRA)
                {
                    this.leave_page(cx);
                }
                this.hear_app(cx);
            }
        });
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo or a git URL"));
        let entered = cx.subscribe(&address, |this, _, event: &InputEvent, cx| match event {
            // Only the address: the field may still hold the keys when the
            // question whether to trust it opens, which takes a click.
            InputEvent::PressEnter { .. } if matches!(this.question, Some(Question::Add)) => {
                this.answer(true, cx);
            },
            InputEvent::Change => cx.notify(),
            _ => {},
        });
        // What a plugin draws may have changed behind this window.
        let raised = cx.observe_window_activation(window, |this, window, cx| {
            this.sync_page(window, cx);
            if window.is_window_active() && !this.page.hidden {
                this.draw_pictures(cx);
                // As may whether it has settings.
                cx.notify();
            }
        });
        let sized = cx.observe_window_bounds(window, |this, window, cx| {
            this.sync_page(window, cx);
        });
        let id = window.window_handle().window_id();
        cx.on_release(move |this: &mut Self, cx| {
            this.leave_page(cx);
            // Also pages of ones shown before: hidden, but still in it.
            if let Some(app) = this.app.as_ref().and_then(WeakEntity::upgrade) {
                app.update(cx, |app, _| app.host_window_closing(id));
            }
        })
        .detach();
        let mut this = Self {
            own: folders.own(),
            folders,
            list,
            bundled: Vec::new(),
            repositories: repositories::Repositories::default(),
            catalogs_pending: false,
            listed: Listed::Loading,
            installed: Vec::new(),
            read: false,
            pictures: tile::Pictures::default(),
            updates: updates::Updates::default(),
            spaces: space::Spaces::default(),
            waiting: None,
            reads: 0,
            behind: false,
            busy: None,
            question: None,
            asks_scroll: ScrollHandle::new(),
            problem: None,
            search,
            address,
            refused: None,
            app: app.map(|app| app.downgrade()),
            page: page::Page::default(),
            barred,
            within: false,
            focus: cx.focus_handle(),
            _heard: vec![changes, entered, raised, sized],
        };
        this._heard.push(
            cx.observe_global::<crate::app::plugins::ChangedElsewhere>(|this, cx| {
                // A change going on here may have read them already.
                this.behind = this.busy.is_some();
                if !this.behind {
                    this.read_installed(cx);
                }
            }),
        );
        #[cfg(feature = "mcp-servers")]
        this._heard
            .push(cx.observe_global::<CatalogsImported>(|this, cx| {
                this.read_repositories(cx);
            }));
        this.read_bundled(cx);
        this.read_repositories(cx);
        this.load(cx);
        this.read_installed(cx);
        this.hear_app(cx);
        this
    }

    /// As a page of Settings, which draws the bar.
    #[cfg(feature = "connections")]
    pub(crate) fn within(mut self) -> Self {
        self.within = true;
        self
    }

    /// Reads optional plugins shipped with this app, off the main thread.
    fn read_bundled(&mut self, cx: &mut Context<Self>) {
        let folders = self.folders.clone();
        let bundled = cx.background_executor().spawn(async move {
            let bundled = plugins::bundled(&folders.bundled_plugins());
            let pictures = tile::listed(&bundled);
            let made = space::shipped(&bundled);
            (bundled, pictures, made)
        });
        cx.spawn(async move |this, cx| {
            let (bundled, pictures, made) = bundled.await;
            let _ = this.update(cx, |this, cx| {
                this.pictures.bundled = pictures;
                this.bundled = bundled;
                this.spaces.shipped = made;
                this.draw_pictures(cx);
                this.read_versions(cx);
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    /// Fetches the reviewed list.
    fn load(&mut self, cx: &mut Context<Self>) {
        self.listed = Listed::Loading;
        cx.notify();
        let (folders, list) = (self.folders.clone(), self.list.clone());
        let listed = cx.background_executor().spawn(async move {
            let listed = plugins::listed(&folders.app_name(), list.as_deref())?;
            let pictures = tile::listed(&listed);
            Ok((listed, pictures))
        });
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let _ = this.update(cx, |this, cx| {
                this.listed = match listed {
                    Ok((listed, pictures)) => {
                        this.pictures.listed = pictures;
                        Listed::Ready(listed)
                    },
                    Err(problem) => Listed::Failed(problem),
                };
                this.draw_pictures(cx);
                this.read_versions(cx);
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    /// Reads what is installed, from the disk.
    fn read_installed(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.own.clone() else {
            return;
        };
        self.reads += 1;
        let reads = self.reads;
        let folders = self.folders.clone();
        let installed = cx
            .background_executor()
            .spawn(async move { read_installed(&own, &folders.plugins_on()) });
        cx.spawn(async move |this, cx| {
            let installed = installed.await;
            let _ = this.update(cx, |this, cx| {
                // Read before a change that is still going on, or was since, or
                // before a later read.
                if this.reads != reads {
                    return;
                }
                this.read = true;
                match installed {
                    Ok(installed) => this.show_installed(installed, cx),
                    Err(problem) => this.problem = Some(problem),
                }
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    fn show_installed(&mut self, (installed, pictures): Read, cx: &mut Context<Self>) {
        self.installed = installed;
        self.pictures.own = pictures;
        self.find_page(cx);
        self.draw_pictures(cx);
        self.read_versions(cx);
        self.measure(cx);
    }

    fn install(&mut self, listing: Listing, cx: &mut Context<Self>) {
        let title = listing.title.clone();
        let folders = self.folders.clone();
        let unreviewed = listing.unreviewed().map(str::to_owned);
        self.change(listing.id(), title, unreviewed, cx, move |own, asked| {
            let may = |asks| wait_for_answer(asked, asks);
            rivals::settle_first(own, &folders, asked, |meets| {
                plugins::install_with(own, &folders.shipped(), &listing, &may, meets)
            })
        });
    }

    /// Opens the question for a repository's address.
    fn ask_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refused = None;
        self.question = Some(Question::Add);
        self.address.update(cx, |address, cx| {
            address.set_value("", window, cx);
            address.focus(window, cx);
        });
        cx.notify();
    }

    /// Installs from the repository typed, or adds it if it lists plugins, or
    /// says why it is not one.
    fn add(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value().trim().to_owned();
        let id = match crate::packages::source_id(&address) {
            Ok(id) => id,
            Err(problem) => {
                self.refused = Some((address, problem));
                self.question = Some(Question::Add);
                return;
            },
        };
        let name = id.rsplit('/').next().unwrap_or(&id).to_owned();
        let folders = self.folders.clone();
        self.change(id, name, Some(address.clone()), cx, move |own, asked| {
            if repositories::add(own, &folders, &address)? {
                return Ok(());
            }
            let may = |asks| wait_for_answer(asked, asks);
            rivals::settle_first(own, &folders, asked, |meets| {
                plugins::install_address_with(own, &folders.shipped(), &address, &may, meets)
            })
        });
    }

    fn remove(&mut self, id: String, title: String, cx: &mut Context<Self>) {
        let folders = self.folders.clone();
        let profile = self.folders.profile.clone();
        let (removed, hears) = oneshot::channel();
        self.change(id.clone(), title, None, cx, move |own, _| {
            let removal = plugins::Removal::new(own, &id);
            plugins::remove(own, &id)?;
            match removal.and_then(|removed| removed.gone(own, &folders)) {
                Ok(mods) => {
                    let _ = removed.send(mods);
                },
                Err(error) => tracing::warn!("Browser profiles were left unchanged: {error}"),
            }
            Ok(())
        });
        // Dropped unsent when it was not removed.
        cx.spawn(async move |_, cx| {
            if let Ok(mods) = hears.await {
                cx.update(|cx| crate::browser::uninstalled(profile.as_deref(), mods, cx))
                    .await;
            }
        })
        .detach();
    }

    fn turn(&mut self, id: String, title: String, on: bool, cx: &mut Context<Self>) {
        let folders = self.folders.clone();
        self.change(id.clone(), title, None, cx, move |own, asked| {
            let shipped = folders.plugins_on();
            if on {
                rivals::settle(own, &shipped, &id, asked)?;
            }
            plugins::set_enabled_with(own, &shipped, &id, on)
        });
    }

    /// Runs `change` on the plugin `id`, showing it busy, then lays the app
    /// over again. A thread of its own, since it may wait on git, or on the
    /// user, for minutes. It goes on if this window closes, except that a
    /// question left open is then answered no.
    fn change(
        &mut self,
        id: String,
        title: String,
        unreviewed: Option<String>,
        cx: &mut Context<Self>,
        change: impl FnOnce(&std::path::Path, &mpsc::UnboundedSender<Asked>) -> Result<(), String>
        + Send
        + 'static,
    ) {
        let Some(own) = self.own.clone().filter(|_| self.can_change()) else {
            return;
        };
        self.reads += 1;
        let turns_on = (!self.is_on(&id)).then(|| id.clone());
        self.busy = Some(Busy {
            id,
            title: title.clone(),
            updating: false,
        });
        self.problem = None;
        cx.notify();
        let folders = self.folders.clone();
        let shipped = folders.clone();
        let (ask, mut asked) = mpsc::unbounded::<Asked>();
        let (finish, finished) = oneshot::channel();
        let started = std::thread::Builder::new()
            .name("plugins".to_owned())
            .spawn(move || {
                let done = change(&own, &ask);
                drop(ask);
                let _ = finish.send((done, read_installed(&own, &shipped.plugins_on())));
            });
        if let Err(error) = started {
            tracing::warn!("cannot start changing a plugin: {error}");
        }
        cx.spawn(async move |this, cx| {
            while let Some(asked) = asked.next().await {
                let (title, unreviewed) = (title.clone(), unreviewed.clone());
                let _ = this.update(cx, |this, cx| {
                    this.asks_scroll = ScrollHandle::new();
                    this.question = Some(match asked {
                        Asked::Install(asks, answer) => Question::Install {
                            title,
                            unreviewed,
                            asks,
                            answer,
                        },
                        Asked::Rivals(rivals, answer) => Question::Rivals {
                            title,
                            rivals,
                            answer,
                        },
                    });
                    this.notify_visible(cx);
                });
            }
            let (done, installed) = finished.await.unwrap_or_else(|_| {
                let problem = "it stopped before it was done".to_owned();
                (Err(problem.clone()), Err(problem))
            });
            if done.is_ok() {
                // Another version is in the same folder.
                let edited = this.read_with(cx, |this, _| {
                    this.busy.as_ref().is_some_and(|busy| busy.updating)
                });
                let edited = edited.unwrap_or(true);
                crate::app::plugins::packages_changed(folders, edited, cx).await;
                // One installed or turned on may show the user where it is.
                let on = |plugin: &&Plugin| {
                    let id = turns_on.as_ref();
                    plugin.enabled && id.is_some_and(|id| plugin.id.eq_ignore_ascii_case(id))
                };
                let plugins = installed.as_ref().ok().map(|(plugins, _)| plugins);
                if let Some(plugin) = plugins.and_then(|plugins| plugins.iter().find(on)) {
                    cx.update(|cx| crate::app::plugins::welcome(&plugin.folder, cx));
                }
            }
            let _ = this.update(cx, |this, cx| {
                // With the change done, so no row can be clicked as it was.
                this.busy = None;
                if std::mem::take(&mut this.behind) {
                    this.read_installed(cx);
                }
                this.question = None;
                this.read_repositories(cx);
                if let Ok(installed) = installed {
                    this.show_installed(installed, cx);
                }
                this.problem = done
                    .err()
                    .filter(|problem| problem != plugins::DECLINED)
                    .map(|problem| {
                        tracing::warn!("{title}: {problem}");
                        let first = in_short(&problem);
                        format!("{title}: {first}")
                    });
                // What the app ships may have changed since it was listed.
                if this.problem.is_some() {
                    this.read_bundled(cx);
                }
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    /// Answers the open question.
    fn answer(&mut self, yes: bool, cx: &mut Context<Self>) {
        match self.question.take() {
            Some(Question::Install { answer, .. }) => {
                let _ = answer.send(yes);
            },
            Some(Question::Rivals { answer, .. }) if yes => {
                let _ = answer.send(rivals::Choice::Only);
            },
            Some(Question::Add) if yes => self.add(cx),
            Some(Question::Remove { id, title, .. }) if yes => self.remove(id, title, cx),
            Some(Question::RemoveRepository { id, name }) if yes => {
                self.remove_repository(id, name, cx);
            },
            _ => {},
        }
        cx.notify();
    }

    /// Escape or ⌘W: says no to an open question, else closes the window.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.question.is_some() {
            self.answer(false, cx);
        } else {
            window.remove_window();
        }
    }

    /// The ids of the plugins it shows as on.
    #[cfg(all(
        test,
        unix,
        feature = "markdown",
        any(feature = "acp", feature = "chat"),
        not(feature = "sealed")
    ))]
    pub(crate) fn turned_on(&self) -> Vec<&str> {
        (self.installed.iter())
            .filter(|plugin| plugin.enabled)
            .map(|plugin| plugin.id.as_str())
            .collect()
    }

    fn is_installed(&self, id: &str) -> bool {
        self.installed
            .iter()
            .any(|plugin| plugin.id.eq_ignore_ascii_case(id))
    }

    fn is_on(&self, id: &str) -> bool {
        (self.installed.iter()).any(|plugin| plugin.enabled && plugin.id.eq_ignore_ascii_case(id))
    }

    fn can_change(&self) -> bool {
        self.read && self.busy.is_none() && self.own.is_some()
    }

    fn is_busy(&self, id: &str) -> bool {
        self.busy.as_ref().is_some_and(|busy| busy.id == id)
    }

    /// The reviewed entry the installed `plugin` came from, if it is listed.
    fn listing(&self, plugin: &Plugin) -> Option<&Listing> {
        self.listing_of(&plugin.id)
    }

    fn listing_of(&self, id: &str) -> Option<&Listing> {
        if let Some(listing) = self
            .bundled
            .iter()
            .find(|listing| listing.id().eq_ignore_ascii_case(id))
        {
            return Some(listing);
        }
        if let Some(listing) = self.repositories.listing(id) {
            return Some(listing);
        }
        let Listed::Ready(listed) = &self.listed else {
            return None;
        };
        listed
            .iter()
            .find(|listing| listing.id().eq_ignore_ascii_case(id))
    }
}

fn read_installed(own: &std::path::Path, on: &[PathBuf]) -> Result<Read, String> {
    let installed = plugins::installed_with(own, on)?;
    let pictures = tile::own(&installed);
    Ok((installed, pictures))
}

/// Shows what a plugin asks and waits, on its install's thread, for the
/// user's answer; no, once the window is gone.
fn wait_for_answer(asked: &mpsc::UnboundedSender<Asked>, asks: Vec<Ask>) -> bool {
    let (answer, answered) = std::sync::mpsc::channel();
    asked.unbounded_send(Asked::Install(asks, answer)).is_ok() && answered.recv().unwrap_or(false)
}

/// One line of `problem`: our own hint in brackets if it ends with one, else
/// the first, as git explains itself over several.
fn in_short(problem: &str) -> &str {
    let hint = problem.lines().last().and_then(|line| {
        line.strip_prefix('(')
            .and_then(|line| line.strip_suffix(')'))
    });
    hint.or_else(|| problem.lines().next()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_problem_shows_its_hint_or_its_first_line() {
        let short = super::in_short;
        assert_eq!(short("git clone: no\n(check the name)"), "check the name");
        assert_eq!(short("git clone: no\n\nPlease make sure"), "git clone: no");
        assert_eq!(short(""), "");
    }
}
