//! An app's folders: the shell and its mods, loaded, reloaded, and
//! messaged. Each folder ([`Roots`]) is laid out as:
//!
//! ```text
//! app/
//!   main.luau            the shell: lays out the whole window
//!   style.luau           optional stylesheet: colors, radii, rules
//!   mods/
//!     explorer/main.luau a mod; the shell places it by name or region
//! ```

// keep-sorted start
mod agent_tools;
mod agents;
mod ahead;
mod capture;
mod cause;
mod commands;
mod context;
mod diagnose;
mod explain;
mod gallery;
mod history;
mod incremental;
mod kept;
mod limited;
mod load;
mod look;
mod luau_mount;
mod messages;
pub mod personal;
mod preview;
mod render;
mod scope;
mod sent_state;
mod show;
mod slot;
mod suggest;
mod text;
mod waiting;
mod windows;
// keep-sorted end

pub use {
    agent_tools::AgentTools,
    agents::{AgentOffer, agent_mod},
    ahead::ReadAhead,
    capture::{
        CaptureError, CaptureGrant, CapturePicker, ComponentCapture, ComponentReplay, EditPreview,
        EditUndo, InteractionPreview, InteractionReplay, ReplayJob, ReplayResult, ReplayedEdit,
    },
    cause::ViewCause,
    context::ViewContext,
    diagnose::ViewDiagnostics,
    gallery::CatalogueJob,
    history::{ViewSample, ViewWork, causal},
    incremental::{PreparedCatalogue, PreparedShell, ShellLoader, ShellReload},
    preview::InertView,
    waiting::{TabsJob, WaitingTabs},
};
pub(crate) use {scope::read_style, sent_state::SentState};

use {
    crate::{
        Appearance, Chrome, Data, Error, Held, Instance, InstanceOf, ListWindow, Node, Request,
        Roots, Rules, Stylesheet, WindowState,
        component::{Component, Library},
        data::SharedData,
        module::{AppData, Meta, Module, Reads},
        persist::{Persist, state_key},
    },
    std::{
        collections::{BTreeMap, BTreeSet, VecDeque},
        path::{Path, PathBuf},
        rc::Rc,
        time::Instant,
    },
};

/// The mod the Developer tools are: docked beside the window or in a
/// window of its own, with the source and state of what is picked.
pub const DEVTOOLS: &str = "devtools";
/// The Developer tools' Activity & Tailor tab mod, brought beside `devtools`
/// and granted access to `app:devtools` activity queries.
pub const DEVTOOLS_ACTIVITY: &str = "devtools-activity";
/// The mod that asks agents for a change (the sparkle), whose runs are the
/// Developer tools' agent sessions.
pub const FEEDBACK: &str = "feedback";
/// The window `feedback` opens its dialog in: an app that keeps `feedback`
/// gets it too.
pub const FEEDBACK_WINDOW: &str = "feedback-window";

/// The name messages use for the shell.
pub const SHELL: &str = "shell";

/// Messages one click may cause, counting those modules send on, so two mods
/// that answer each other cannot hang the window.
const MAX_MESSAGES: usize = 64;

/// Every message one click may cause, including those to providers and
/// topics, which do not run an `update` here but still cost: a provider's
/// queue fills, a topic is saved.
const MAX_SENDS: usize = 1024;

/// The most messages one `update` may send.
const MAX_SENDS_PER_UPDATE: usize = 256;

pub struct Workspace {
    personal: Option<Box<personal::Layer>>,
    entry_statuses: Option<crate::entries::EntryStatuses>,
    /// Hears each new element problem, any module's.
    view_diagnostics: Option<ViewDiagnostics>,
    /// What was told of each module's view problems.
    told: BTreeMap<String, diagnose::Told>,
    /// Set while reloading, which reports every entry at its end.
    reloading: bool,
    /// Whether views are read strictly, as a check reads them.
    strict: bool,
    /// Where entries' views are published as they draw, and the draw each
    /// was published at.
    shared: Option<(crate::entries::Entries, BTreeMap<String, u64>)>,
    roots: Roots,
    /// A static checked shell must stay isolated even when a host
    /// reconciles package roots or requests a full reload at launch.
    inert: bool,
    shell_generation: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// The components mods can `use`.
    library: Library,
    /// Each miniapp entry's own components and stylesheet, by mod name.
    scopes: BTreeMap<String, scope::Scope>,
    /// The same, loaded on their own for the window's list.
    components: Vec<Component>,
    shell: Slot,
    mods: BTreeMap<String, Slot>,
    /// Only live windows may postpone a mod that waits to be mounted. Keep each
    /// layer's source from this reload so first use never has to reopen its file.
    defer_entries: bool,
    waiting: waiting::Waiting,
    /// Each component's live preview, by its module name: `demo:<name>`.
    demos: BTreeMap<String, Slot>,
    /// Mod and component instances drawn in the last render, by key
    /// ([`Instance::key`]).
    instances: BTreeMap<String, Mounted>,
    /// `ui.luau` components ([`luau_mount`]).
    luau: crate::luau_mount::Mounts,
    capture_picker: Option<CapturePicker>,
    stylesheet: Rc<Stylesheet>,
    style_error: Option<Error>,
    /// The languages the user prefers, most preferred first, and the
    /// app's words in the best of them.
    languages: Vec<unic_langid::LanguageIdentifier>,
    words: crate::words::Words,
    /// Why some of the app's messages did not load.
    words_errors: Vec<Error>,
    dark: bool,
    /// Whether the system is dark, whatever the window is: `None` until the
    /// app says (and in checks).
    system_dark: Option<bool>,
    /// The appearance the user chose, and what the app adds about it
    /// (the themes), as views see them in `app.appearance`.
    appearance: (Appearance, BTreeMap<String, Data>),
    /// The window as views see it, `app.window`.
    window: WindowState,
    /// Modifier keys held in the active window, `app.modifiers`.
    modifiers: Held,
    /// The page zoom, `app.zoom`: 1 for 100%.
    zoom: f32,
    /// Open mod windows, whose views see their own state instead of the shell's.
    mod_windows: BTreeMap<String, WindowState>,
    /// The mounted copies windows of their own show (`app:window` with an
    /// `id`), by key, each with the module that asked.
    window_panes: BTreeMap<String, (String, Instance)>,
    /// Compile-time host capabilities; separate from provider-published data.
    capabilities: BTreeMap<String, bool>,
    /// What the host shares with every view under `app`, such as
    /// `app.system`; modules cannot read the machine themselves. Stored in
    /// [`SharedData`] so unchanged large slices are cloned, compared, and
    /// size-cached in O(1).
    host: BTreeMap<String, SharedData>,
    /// Why a source of shared data, such as a provider, has nothing to share.
    host_problems: BTreeMap<String, Error>,
    trace: std::rc::Weak<causal::Session>,
    /// Messages for providers that the app forwards outside this workspace.
    outbox: Vec<(String, String, Data)>,
    /// What instances no longer drawn sent as they left, to deliver next.
    left: Vec<(String, String, Data)>,
    /// What modules asked of the app itself (`to = "app:<what>"`), with
    /// who asked, for the app to carry out.
    requests: Vec<(String, Request)>,
    /// Where state outlives the app; nothing is saved without it.
    persist: Option<Box<dyn Persist>>,
    /// What instances start from next (`app:window-restore`), by key.
    returned: sent_state::Returned,
    /// The last value published on each topic (`to = "topic:<name>"`).
    topics: BTreeMap<String, Data>,
    /// What views last got as `app`.
    app: Rc<AppData>,
    /// When each key of `app` last changed, for views to tell whether
    /// what they read is still current.
    versions: Versions,
    unsaved_topics: BTreeSet<String>, // cleared on disk: see `Module::is_saved`
    /// As `app`, for modules that may not read the user's chats.
    limited: limited::Limited,
    /// Counts stylesheet loads: every view draws again after one.
    style_generation: u64,
    /// Counts the views run, so a caller can tell whether any was.
    views_run: usize,
    /// Whether the component catalogue previews and demos are drawn (the
    /// Components window is open); otherwise previews and demos are deferred.
    demos_shown: bool,
    /// How far the previews and demos are loaded, while hidden or loading.
    gallery: gallery::Gallery,
    /// When true (live windows), skip rendering mods that are neither mounted
    /// in a visible view, open in a mod window, nor assigned to a region.
    visible_mods_only: bool,
}

/// A count for each key of `app`, raised when its value changes, and one
/// raised when any does.
#[derive(Default)]
struct Versions {
    /// Same snapshot as Workspace::app, for refining changed key stamps.
    current: Rc<AppData>,
    appearance: u64,
    // Native worker revision last installed for a host key. Kept separate
    // from cache invalidation, which compares actual data.
    sources: BTreeMap<String, crate::perf::ProviderInput>,
    keys: BTreeMap<String, u64>,
    any: u64,
}

impl Versions {
    /// Raises the count of every key whose value differs from `old` to `new`.
    /// Short-circuits in O(1) via [`SharedData::ptr_eq`] for unchanged shared
    /// slices.
    fn compare(&mut self, old: &AppData, new: &Rc<AppData>) {
        self.current = new.clone();
        let gone = old.keys().filter(|key| !new.contains_key(*key));
        let changed = new
            .iter()
            .filter(|(key, value)| old.get(*key).is_none_or(|prev| prev != *value))
            .map(|(key, _)| key);
        let keys: Vec<String> = gone.chain(changed).cloned().collect();
        for key in keys {
            self.any += 1;
            if key == "appearance" {
                self.appearance = self.any;
            }
            self.keys.insert(key, self.any);
        }
    }

    /// Where `reads` stand now.
    fn stamp(&self, reads: &Reads) -> Stamp {
        match reads {
            Reads::All => Stamp::All(self.any),
            Reads::Keys(keys) => Stamp::Keys(
                keys.iter()
                    .map(|key| (key.clone(), self.keys.get(key).copied().unwrap_or(0)))
                    .collect(),
            ),
        }
    }
}

/// The counts of the keys of `app` a view read, when it was drawn.
#[derive(Debug)]
enum Stamp {
    All(u64),
    Keys(Vec<(String, u64)>),
}

impl Stamp {
    fn reads(&self, key: &str) -> bool {
        match self {
            Self::All(_) => true,
            Self::Keys(keys) => keys.iter().any(|(name, _)| name == key),
        }
    }
}

/// What a view was drawn from, besides its state and props.
#[derive(Debug)]
struct Drawn {
    revisions: slot::Revisions,
    style_generation: u64,
    stamp: Stamp,
    window: Option<WindowState>,
}

/// An instance the app keeps: its module, and what it is an instance of.
struct Mounted {
    slot: Slot,
    of: InstanceOf,
    /// The module that drew it, which `to = "parent"` reaches.
    owner: String,
    /// The mod whose own window it draws in, as its view last did (it
    /// inherits the window of whoever draws it); `None` in the main window.
    home: Option<String>,
    /// Its window changed as it was drawn: it hears `app/window` once.
    rehomed: bool,
}

/// Why a module's state was not kept: it holds what cannot be saved.
fn lost_state(error: Error) -> Error {
    error.context("state is not kept across reloads or launches")
}

/// Instances one render may hold: each is a Luau state of its own.
const MAX_INSTANCES: usize = 256;

/// What an instance calls the module that drew it in a send's `to`.
pub const PARENT: &str = "parent";

/// How a message names a topic: `to = "topic:tabs/main"` publishes `msg`
/// to every module subscribed to `tabs/main`.
pub const TOPIC: &str = "topic:";

/// The topic a provider's data is published on: `provider/git`.
const PROVIDER_TOPIC: &str = "provider/";
/// Topics only the app itself publishes: `app/inspect`.
const APP_TOPIC: &str = "app/";
/// Topics only the shell publishes, so what it says there can be trusted.
const SHELL_TOPIC: &str = "shell/";

/// Longest a topic name can be.
const MAX_TOPIC: usize = 128;

/// How a message names a provider rather than a mod.
pub const PROVIDER: &str = "provider:";

/// How a component's live preview is named among modules: `demo:tabs`. A
/// demo only talks to itself: its messages to other mods and providers, and
/// its app commands, go nowhere.
pub const DEMO: &str = "demo:";

/// Whether `name` is a scratch mod's (`app:window` with `state =
/// "scratch"`), or something it mounted: what it keeps lasts as long as its
/// window, and is never saved.
pub(crate) fn scratch(name: &str) -> bool {
    crate::entries::is_scratch(name)
}

/// A module and what it last drew. A module that fails to load keeps
/// running its previous version, so a broken edit shows its error beside
/// the last good view instead of blanking the window.
#[derive(Default)]
pub struct Slot {
    brief: Option<crate::Brief>, // what it tells new chats (`app:brief`)
    personal: Option<Box<personal::Overrides>>,
    /// The last working module and its file path until the new module's first
    /// view succeeds.
    rollback: Option<(Module, Option<PathBuf>)>,
    module: Option<Module>,
    /// The file it was last loaded from.
    source: Option<PathBuf>,
    /// What `source` may not read, once asked.
    limited: std::cell::OnceCell<limited::Withheld>,
    view: Option<Node>,
    /// The mod's own `styles`, which apply only to what it draws, over
    /// `scoped`.
    rules: Rules,
    /// Its miniapp entry's `style.luau` rules, when it belongs to one.
    scoped: Rules,
    load_error: Option<Error>,
    update_error: Option<Error>,
    view_error: Option<Error>,
    /// Children of the view that could not be read, each marked in place.
    broken: Vec<Error>,
    /// What the view drew that is noted but not marked.
    notes: Vec<Error>,
    /// Whether its view is read strictly, as a check reads it.
    strict: bool,
    /// Counts its loads, so problems told of an older source are told
    /// again.
    loads: u64,
    /// Counts the views it drew.
    draws: u64,
    /// Distinguishes a remounted owner even when its counters start over.
    action_key: std::hash::RandomState,
    desktop_preview: commands::PreviewOwner,
    /// The keys of `app` its last view read.
    reads: Reads,
    /// The state saved from an earlier run, for its first load.
    restored: Option<Data>,
    /// The state last saved, so an unchanged one is not saved again.
    saved: Option<Data>,
    /// What an instance is drawn with; nil for a mod in its own place.
    props: Data,
    /// Loaded since its topics were last handed to it.
    fresh: bool,
    /// Its state, props or lists changed since it was last drawn, or it
    /// was never drawn: its view must run again.
    dirty: Option<ViewCause>,
    /// The last cache miss, kept across cache hits.
    cause: Option<ViewCause>,
    history: Option<Box<history::History>>,
    /// What its view read when last drawn; while that is current and it is
    /// not `dirty`, drawing again would draw the same.
    drawn: Option<Drawn>,
    /// Which rows each of its lists builds, by the list's `id`.
    lists: BTreeMap<String, ListWindow>,
}

impl Workspace {
    /// Loads the app from `roots`. Never fails: problems are kept on each
    /// module's [`Slot`] for the window to show.
    pub fn open(roots: impl Into<Roots>, dark: bool) -> Self {
        Self::open_with(roots, dark, None)
    }

    /// The same, restoring each mod's state from `persist` and saving it
    /// there as it changes.
    pub fn open_with(
        roots: impl Into<Roots>,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
    ) -> Self {
        Self::open_with_capabilities(roots, dark, persist, BTreeMap::new())
    }

    /// Loads with the host's compiled capabilities already available to
    /// the very first view as `app.capabilities`, including headless checks.
    pub fn open_with_capabilities(
        roots: impl Into<Roots>,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
    ) -> Self {
        Self::build(roots, dark, persist, capabilities, true)
    }

    /// The same for a window: the component demos, dozens of states the
    /// window draws only in its Components window, load when that opens
    /// ([`Self::show_demos`]) rather than with the app.
    pub fn open_for_window(
        roots: impl Into<Roots>,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
    ) -> Self {
        Self::build(roots, dark, persist, capabilities, false)
    }

    fn build(
        roots: impl Into<Roots>,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
        demos_shown: bool,
    ) -> Self {
        let mut workspace = Self::unloaded(roots.into(), dark, persist, capabilities, demos_shown);
        workspace.reload();
        workspace
    }

    fn blank(
        roots: Roots,
        dark: bool,
        persist: Option<Box<dyn Persist>>,
        capabilities: BTreeMap<String, bool>,
        demos_shown: bool,
    ) -> Self {
        Self {
            entry_statuses: None,
            view_diagnostics: None,
            told: BTreeMap::new(),
            reloading: false,
            strict: false,
            shared: None,
            roots,
            inert: false,
            shell_generation: Default::default(),
            library: Library::default(),
            scopes: BTreeMap::new(),
            components: Vec::new(),
            personal: None,
            shell: Slot::default(),
            mods: BTreeMap::new(),
            defer_entries: !demos_shown,
            waiting: waiting::Waiting::default(),
            demos: BTreeMap::new(),
            instances: BTreeMap::new(),
            luau: crate::luau_mount::Mounts::default(),
            capture_picker: None,
            stylesheet: Rc::default(),
            style_error: None,
            languages: Vec::new(),
            words: crate::words::Words::default(),
            words_errors: Vec::new(),
            dark,
            system_dark: None,
            window: WindowState::default(),
            modifiers: Held::default(),
            zoom: 1.,
            mod_windows: BTreeMap::new(),
            window_panes: BTreeMap::new(),
            capabilities,
            host: BTreeMap::new(),
            host_problems: BTreeMap::new(),
            trace: Default::default(),
            outbox: Vec::new(),
            left: Vec::new(),
            requests: Vec::new(),
            appearance: (Appearance::System, BTreeMap::new()),
            topics: persist
                .as_ref()
                .map(|persist| crate::persist::saved_topics(&**persist))
                .unwrap_or_default(),
            persist,
            returned: sent_state::Returned::default(),
            app: Rc::new(AppData::new()),
            versions: Versions::default(),
            unsaved_topics: BTreeSet::new(),
            limited: limited::Limited::default(),
            style_generation: 0,
            views_run: 0,
            // Headless checks see every demo; a window has them off until
            // its Components window opens.
            demos_shown,
            gallery: gallery::Gallery::default(),
            visible_mods_only: false,
        }
    }

    /// The state `module` saved in an earlier run, or the one it was sent
    /// with.
    fn restore(&self, module: &str) -> Option<Data> {
        if scratch(module) {
            return None;
        }
        let saved = self.persist.as_ref();
        saved
            .and_then(|persist| persist.state(&state_key(module)))
            .or_else(|| self.sent_state(module))
    }

    /// Saves every module's state that changed since it was last saved.
    fn save(&mut self) {
        let Some(persist) = &self.persist else {
            return;
        };
        let slots = std::iter::once((SHELL, &mut self.shell))
            .chain(
                self.mods
                    .iter_mut()
                    .filter(|(name, _)| !scratch(name))
                    .map(|(name, slot)| (name.as_str(), slot)),
            )
            // A preview's instances are as passing as the preview, and a
            // scratch mod's as its window.
            .chain(
                self.instances
                    .iter_mut()
                    .filter(|(key, mounted)| {
                        !mounted.owner.starts_with(DEMO)
                            && !scratch(&mounted.owner)
                            && !scratch(key)
                    })
                    .map(|(key, mounted)| (key.as_str(), &mut mounted.slot)),
            );
        for (name, slot) in slots {
            let state = match slot.module.as_mut().and_then(Module::state_for_save) {
                Some(Ok(state)) => state,
                Some(Err(error)) => {
                    slot.update_error.get_or_insert_with(|| lost_state(error));
                    continue;
                },
                None => continue,
            };
            if slot.saved.as_ref() != Some(&state) {
                persist.save_state(&state_key(name), &state);
                slot.saved = Some(state);
            }
        }
    }

    /// Saves what changed and waits until it is kept: for quitting.
    pub fn flush(&mut self) {
        self.save();
        if let Some(persist) = &self.persist {
            persist.flush();
        }
    }

    pub fn roots(&self) -> &Roots {
        &self.roots
    }

    /// Loads the app from `roots` instead, such as when a package is
    /// installed, keeping the state of mods that stay.
    /// Static preview workspaces never accept source roots.
    pub fn set_roots(&mut self, roots: Roots) {
        self.set_roots_using(roots, |_| None);
    }

    fn set_roots_using(
        &mut self,
        roots: Roots,
        prepared: impl FnOnce(&mut Self) -> Option<Vec<Component>>,
    ) {
        if self.inert {
            return;
        }
        if roots != self.roots {
            self.shell_generation = Default::default();
        }
        self.roots = roots;
        self.reload_using(prepared, |_| {});
        // Whoever may keep chats now, a package gone or not.
        if let Some(keepers) = self.keepers() {
            self.process([keepers].into());
            self.settle();
        }
    }

    /// Shares `value` with every view as `app.<key>`, and draws again the
    /// views that read it or heard it; how many, so a window can skip a
    /// frame when none did.
    pub fn set_host(&mut self, key: &str, value: Data) -> usize {
        self.set_host_revision(key, value, None)
    }

    /// The last worker revision installed under this key in this workspace.
    /// Numbers are local to the provider's current lifetime.
    pub fn host_revision(&self, key: &str) -> Option<crate::perf::ProviderRevision> {
        self.versions.sources.get(key).map(|input| input.revision)
    }

    /// Install an accepted worker result. Its revision is metadata only:
    /// equal data still reuses cached views.
    pub fn set_host_revision(
        &mut self,
        key: &str,
        value: Data,
        revision: Option<crate::perf::ProviderRevision>,
    ) -> usize {
        self.set_host_input(key, value, revision.map(Into::into))
    }

    /// Preserve the worker identity as well as the counters for live hosts.
    pub fn set_host_input(
        &mut self,
        key: &str,
        value: Data,
        input: Option<crate::perf::ProviderInput>,
    ) -> usize {
        let dispatch = input
            .and_then(|source| source.dispatch)
            .map(std::num::NonZeroU64::get);
        let _span = crate::span!("provider.apply", provider = key, flow_end = dispatch).entered();
        let (started, before) = (Instant::now(), self.views_run);
        crate::perf::mark("apply", key);
        if let Some(source) = input {
            self.versions.sources.insert(key.to_owned(), source);
        } else {
            self.versions.sources.remove(key);
        }
        self.apply_publication(key, value);
        crate::perf::mark("applied", key);
        let drawn = self.views_run - before;
        if let Some(source) = input {
            tracing::trace!(target: "moonframe::interaction", stage="applied", at_us=%crate::perf::unix_micros(),
                scope=%key.escape_debug(), worker=?source.worker, dispatch=?source.dispatch,
                request=source.revision.request, generation=source.revision.generation, drawn, "applied revision");
        }
        let elapsed = started.elapsed();
        crate::perf!(
            elapsed,
            "provider {key}: published, {drawn} views ran in {elapsed:.1?}"
        );
        drawn
    }

    /// Tells the module `to`, if it subscribes to the app's own topic
    /// `app/<name>` (which no mod can publish or forge), and draws again.
    /// Only `to` hears it, and it is not kept.
    pub fn app_topic(&mut self, name: &str, to: &str, value: Data) {
        let deliveries: VecDeque<_> = self
            .deliveries(&format!("{APP_TOPIC}{name}"), &value)
            .into_iter()
            .filter(|(_, key, _)| key == to)
            .collect();
        self.process(deliveries);
        self.settle();
    }

    /// Tells every module that subscribes to the app's own topic
    /// `app/<name>` (which no mod can publish or forge), and draws again.
    /// It is news, not kept: a module loading later does not hear it.
    pub fn app_news(&mut self, name: &str, value: Data) {
        let deliveries = self.deliveries(&format!("{APP_TOPIC}{name}"), &value);
        self.process(deliveries.into());
        self.settle();
    }

    /// Stops sharing `app.<key>`, with the reason when there is one.
    pub fn clear_host(&mut self, key: &str, problem: Option<Error>) {
        self.versions.sources.remove(key);
        self.host.remove(key);
        match problem {
            Some(problem) => self.host_problems.insert(key.to_owned(), problem),
            None => self.host_problems.remove(key),
        };
        self.redraw();
    }

    /// The providers something here wants running: those whose
    /// `app.<name>` a view read when last drawn, and those whose topic
    /// (`provider/<name>`) a module hears. `None` when one wants them all:
    /// a view that went through every key of `app`, or a module that hears
    /// every provider's topic. A name ending in `*` stands for every
    /// provider it starts. A provider no one wants need not start.
    pub fn wanted_providers(&self) -> Option<BTreeSet<String>> {
        let mut wanted = BTreeSet::new();
        let slots = std::iter::once(&self.shell)
            .chain(self.mods.values())
            .chain(self.instances.values().map(|mounted| &mounted.slot));
        for slot in slots {
            match slot.drawn.as_ref().map(|drawn| &drawn.stamp) {
                Some(Stamp::All(_)) => return None,
                Some(Stamp::Keys(keys)) => wanted.extend(keys.iter().map(|(key, _)| key.clone())),
                None => {},
            }
            let Some(module) = &slot.module else {
                continue;
            };
            for pattern in module.subscriptions() {
                match pattern.strip_suffix('*') {
                    // `provider/*`, `prov*`, `*`: every provider's topic.
                    Some(prefix) if PROVIDER_TOPIC.starts_with(prefix) => return None,
                    // `provider/gi*`: every provider whose name starts so.
                    Some(prefix) => {
                        if let Some(start) = prefix.strip_prefix(PROVIDER_TOPIC) {
                            wanted.insert(format!("{start}*"));
                        }
                    },
                    None => {
                        if let Some(name) = pattern.strip_prefix(PROVIDER_TOPIC) {
                            wanted.insert(name.to_owned());
                        }
                    },
                }
            }
        }
        Some(wanted)
    }

    /// Borrow a single provider snapshot without copying any of its lists.
    pub fn host_value(&self, name: &str) -> Option<&Data> {
        self.host.get(name).map(AsRef::as_ref)
    }

    /// Why each source of shared data has nothing to share.
    pub fn host_problems(&self) -> impl Iterator<Item = (&str, &Error)> {
        self.host_problems
            .iter()
            .map(|(key, problem)| (key.as_str(), problem))
    }

    /// Pending destinations in dispatch order. A host can check whether a
    /// whole batch can go to existing workers without starting a provider.
    pub fn outbox_targets(&self) -> impl Iterator<Item = &str> {
        self.outbox.iter().map(|(name, ..)| name.as_str())
    }

    /// Messages mods sent to providers since the last call, as
    /// `(provider, sending module, message)`.
    pub fn take_outbox(&mut self) -> Vec<(String, String, Data)> {
        causal::drained(&self.trace);
        std::mem::take(&mut self.outbox)
    }

    /// Makes `problem` the module `name`'s update error: what it asked of
    /// the app could not be done.
    pub fn refuse(&mut self, name: &str, problem: Error) {
        if let Some(slot) = self.slot_mut(name) {
            slot.update_error = Some(problem);
        }
    }

    /// Whether mods sent providers, or asked the app, something not taken
    /// yet: a redraw that ran mods (an instance told its new window) may
    /// leave some for the app to pass on.
    pub fn has_outgoing(&self) -> bool {
        !self.outbox.is_empty() || !self.requests.is_empty()
    }

    /// What modules asked of the app since the last call, as `(sending
    /// module, request)`, in the order they asked.
    pub fn take_requests(&mut self) -> Vec<(String, Request)> {
        std::mem::take(&mut self.requests)
    }

    /// The menus the shell adds to the menu bar.
    pub fn menus(&self) -> &[crate::AppMenu] {
        self.shell.module.as_ref().map_or(&[], Module::menus)
    }

    /// Whether a shell menu item's check mark changed since the last call,
    /// so the bar is built again.
    pub fn take_menus_changed(&mut self) -> bool {
        self.shell
            .module
            .as_mut()
            .is_some_and(Module::take_menus_changed)
    }

    /// What the About panel shows, as the shell says.
    pub fn about(&self) -> crate::About {
        self.shell
            .module
            .as_ref()
            .and_then(Module::about)
            .cloned()
            .unwrap_or_default()
    }

    /// What the shell asks of the window; the system title bar when it
    /// says nothing or fails to load.
    pub fn chrome(&self) -> Chrome {
        self.shell
            .module
            .as_ref()
            .and_then(Module::window)
            .unwrap_or_default()
    }

    pub fn shell(&self) -> &Slot {
        &self.shell
    }

    /// The shell for [`SHELL`], a component's preview for `demo:<name>`,
    /// else the mod of that name.
    pub fn slot(&self, name: &str) -> Option<&Slot> {
        if name == SHELL {
            Some(&self.shell)
        } else if let Some(mounted) = self.instances.get(name) {
            Some(&mounted.slot)
        } else if name.starts_with(DEMO) {
            self.demos.get(name)
        } else {
            self.mods.get(name)
        }
    }

    fn slot_mut(&mut self, name: &str) -> Option<&mut Slot> {
        if name == SHELL {
            Some(&mut self.shell)
        } else if let Some(mounted) = self.instances.get_mut(name) {
            Some(&mut mounted.slot)
        } else if name.starts_with(DEMO) {
            self.demos.get_mut(name)
        } else {
            self.mods.get_mut(name)
        }
    }

    /// The instance `instance`, drawn by `owner`, and its key as the app
    /// keeps it: what the window draws in its place.
    pub fn instance(&self, owner: &str, instance: &Instance) -> Option<(&str, &Slot)> {
        self.instances
            .get_key_value(&instance.key(owner))
            .map(|(key, mounted)| (key.as_str(), &mounted.slot))
    }

    /// A component's live preview, and the module name its controls send
    /// from.
    pub fn demo(&self, component: &str) -> Option<(&str, &Slot)> {
        self.demos
            .get_key_value(&format!("{DEMO}{component}"))
            .map(|(name, slot)| (name.as_str(), slot))
    }

    /// The mods that asked for `region`, in order.
    pub fn region(&self, region: &str) -> Vec<&str> {
        let mut members: Vec<(i64, &str)> = self
            .mods
            .iter()
            .filter(|(name, _)| !scratch(name))
            .filter_map(|(name, slot)| {
                let meta = slot.meta()?;
                (meta.region.as_deref() == Some(region)).then_some((meta.order, name.as_str()))
            })
            .collect();
        members.sort();
        members.into_iter().map(|(_, name)| name).collect()
    }

    /// Every problem: the stylesheet's, then the shell's, then the mods'.
    pub fn problems(&self) -> Vec<(&str, &Error)> {
        let modules = std::iter::once((SHELL, &self.shell))
            .chain(self.mods.iter().map(|(name, slot)| (name.as_str(), slot)))
            .chain(
                self.instances
                    .iter()
                    .filter(|(_, mounted)| !mounted.owner.starts_with(DEMO))
                    .map(|(key, mounted)| (key.as_str(), &mounted.slot)),
            )
            .flat_map(|(name, slot)| {
                slot.error()
                    .into_iter()
                    .chain(slot.broken())
                    .map(move |error| (name, error))
            });
        let components = self.components.iter().filter_map(|component| {
            component
                .preview
                .as_ref()
                .err()
                .map(|error| (component.path_name(), error))
        });
        // A demo's problem names its file, or the component it was made for.
        let demos = self.components.iter().filter_map(|component| {
            let (_, slot) = self.demo(&component.name)?;
            let error = slot.error()?;
            let name = match component.demo.as_ref().and_then(|demo| demo.path.as_ref()) {
                Some(_) => component.demo_name(),
                None => component.path_name(),
            };
            Some((name, error))
        });
        self.style_error
            .iter()
            .map(|error| ("style", error))
            .chain(self.words_errors.iter().map(|error| ("locales", error)))
            .chain(self.scope_problems())
            .chain(modules)
            .chain(components)
            .chain(demos)
            .chain(self.host_problems())
            .collect()
    }

    pub fn style_error(&self) -> Option<&Error> {
        self.style_error.as_ref()
    }

    /// The language the app's words are shown in, as a BCP 47 tag.
    pub fn locale(&self) -> String {
        self.words.locale()
    }

    /// Shows the app in the first of `tags` (BCP 47, most preferred first)
    /// it has words in, reloading when that changes the list. Tags that do
    /// not parse are skipped; none left means the system's languages.
    pub fn set_languages(&mut self, tags: &[&str]) {
        let mut languages: Vec<unic_langid::LanguageIdentifier> =
            tags.iter().filter_map(|tag| tag.parse().ok()).collect();
        if languages.is_empty() {
            languages = crate::words::requested();
        }
        if languages != self.languages {
            self.languages = languages;
            self.reload();
        }
    }

    /// The shell, each mod and each mounted copy of a mod (a tab's
    /// `editor#1`) with `keys` of its own: who a keystroke nothing nearer
    /// takes goes to. Every copy hears it, so the one on screen does.
    pub fn mod_keys(&self) -> impl Iterator<Item = (&str, &crate::Keys)> {
        std::iter::once((SHELL, &self.shell))
            .chain(self.mods.iter().map(|(name, slot)| (name.as_str(), slot)))
            .chain(
                self.instances
                    .iter()
                    .map(|(key, mounted)| (key.as_str(), &mounted.slot)),
            )
            .filter_map(|(name, slot)| Some((name, slot.keys()?)))
            .filter(|(_, keys)| !keys.is_empty())
    }

    /// Each module with `paste` of its own, and what it hears a paste as:
    /// files or a picture pasted while no field or terminal has focus.
    pub fn mod_pastes(&self) -> impl Iterator<Item = (&str, &Data)> {
        std::iter::once((SHELL, &self.shell))
            .chain(self.mods.iter().map(|(name, slot)| (name.as_str(), slot)))
            .chain(
                self.instances
                    .iter()
                    .map(|(key, mounted)| (key.as_str(), &mounted.slot)),
            )
            .filter_map(|(name, slot)| Some((name, slot.paste()?)))
    }

    pub fn mod_names(&self) -> impl Iterator<Item = &str> {
        self.mods.keys().map(String::as_str)
    }

    /// The `ui.list` with `id` in `owner`'s current view, if any.
    pub fn list(&self, owner: &str, id: &str) -> Option<&crate::List> {
        let view = self.slot(owner)?.view()?;
        crate::module::find_list(view, id)
    }

    /// Total full module `view` runs performed by this workspace.
    pub fn views_run(&self) -> usize {
        self.views_run
    }
}
