//! One loaded module: its own sealed Luau state, its definition, and its
//! state between calls.

// keep-sorted start
pub(crate) mod agent_tools;
pub(crate) mod agents;
mod confine;
pub(crate) mod guard;
mod kept;
mod list_rows;
mod reads;
// keep-sorted end

pub(crate) use list_rows::{ListRefresh, find_list, find_list_mut, visit_lists_mut};

use {
    self::guard::Guard,
    crate::{
        About, AppMenu, Chrome, Data, Error, Keys, List, ListWindow, ModWindowSize, Node, Rules,
        SHELL, Stylesheet, TabKind,
        component::Library,
        data::SharedData,
        headroom::Headroom,
        menus::Menus,
        node,
        peaks::Peaks,
        read::{Cx, Fields, NO_NAMES, Read},
        received::{self, Origin},
        vm::{self, Meter},
    },
    mlua::{Function, Lua, Table, Value},
    std::{
        borrow::Cow,
        cell::RefCell,
        collections::{BTreeMap, BTreeSet},
        rc::Rc,
    },
};

/// What a view gets as `app`, by key. Each slice lives in a [`SharedData`] so
/// unchanged host data is cloned, compared, and size-cached in O(1) across
/// renders and VMs.
pub(crate) type AppData = BTreeMap<String, SharedData>;

/// The keys of `app` a view read: it is drawn again only when one of
/// them changes. Going through all of `app` reads every key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reads {
    Keys(BTreeSet<String>),
    #[default]
    All,
}

/// How a view sees `app`: an empty table whose keys are filled in as the
/// view reads them, so only what it reads crosses into Luau, and the reads
/// are counted.
struct Lens {
    /// The `app` of the view being drawn.
    app: Rc<RefCell<Rc<AppData>>>,
    reads: Rc<RefCell<Reads>>,
    meta: Table,
    fields: Rc<reads::FieldsRead>,
}

impl Lens {
    fn new(lua: &Lua, source: Option<&str>, origin: Origin) -> mlua::Result<Self> {
        // A hidden key is no read either: a change to it draws nothing.
        let shown = move |key: &str| origin != Origin::Received || received::APP.contains(&key);
        let fields = Rc::new(reads::FieldsRead::new(source));
        let tracking = fields.clone();
        let app = Rc::new(RefCell::new(Rc::new(AppData::new())));
        let reads = Rc::new(RefCell::new(Reads::Keys(BTreeSet::new())));
        let meta = lua.create_table()?;
        let (from, seen) = (app.clone(), reads.clone());
        let index = lua.create_function(move |lua, (table, key): (Table, Value)| {
            let Value::String(name) = &key else {
                return Ok(Value::Nil);
            };
            let name = name.to_string_lossy();
            if !shown(&name) {
                return Ok(Value::Nil);
            }
            if let Reads::Keys(keys) = &mut *seen.borrow_mut() {
                keys.insert(name.clone());
            }
            let data = from.borrow().get(&name).cloned();
            let value = match data {
                Some(data) => crate::data::proxy::to_lua(&data, lua)?,
                None => Value::Nil,
            };
            tracking.observe(&name, &value);
            // Read once per view: the next read finds it in place.
            table.raw_set(key, value.clone())?;
            Ok(value)
        })?;
        let (from, seen) = (app.clone(), reads.clone());
        let iter = lua.create_function(move |lua, table: Table| {
            *seen.borrow_mut() = match origin {
                Origin::Received => Reads::Keys(received::APP.iter().map(|&k| k.into()).collect()),
                _ => Reads::All,
            };
            let current = from.borrow().clone();
            for (name, data) in current.iter().filter(|(name, _)| shown(name)) {
                if table.raw_get::<Value>(name.as_str())?.is_nil() {
                    table.raw_set(name.as_str(), crate::data::proxy::to_lua(data, lua)?)?;
                }
            }
            let next = lua.globals().get::<Function>("next")?;
            Ok((next, table))
        })?;
        meta.raw_set("__index", index)?;
        meta.raw_set("__iter", iter)?;
        meta.set_readonly(true);
        Ok(Self {
            app,
            reads,
            meta,
            fields,
        })
    }

    /// A fresh `app` table showing `app`, with no reads yet.
    fn open(&self, lua: &Lua, app: &Rc<AppData>) -> mlua::Result<Table> {
        *self.app.borrow_mut() = app.clone();
        self.fields.reset();
        *self.reads.borrow_mut() = Reads::Keys(BTreeSet::new());
        let table = lua.create_table()?;
        table.set_metatable(Some(self.meta.clone()))?;
        Ok(table)
    }

    /// Updates the backing `app` for deferred list row calls without clearing
    /// the keys recorded so far.
    fn set_app(&self, app: &Rc<AppData>) {
        *self.app.borrow_mut() = app.clone();
    }

    /// What the view read since [`Lens::open`].
    fn reads(&self) -> Reads {
        self.reads.borrow().clone()
    }
}

/// The observable module contract without any VM handles or closures.
#[derive(PartialEq)]
pub(crate) struct Interface {
    init: bool,
    update: bool,
    subscribe: Vec<String>,
    #[cfg(feature = "moondata")]
    subscribe_where: BTreeMap<String, BTreeMap<String, String>>,
    window: Option<Chrome>,
    menus: Option<Menus>,
    desktop: Option<crate::request::Desktop>,
    about: Option<About>,
    keys: Keys,
    paste: Option<Data>,
    agents: Option<agents::Contract>,
    meta: Meta,
}

impl Interface {
    /// A module may publish the same threshold as a tab default. Permit
    /// one matching numeric change, preserving every other contract field.
    pub(crate) fn matches_threshold(&self, mut next: Self, from: u32, to: u32) -> bool {
        if let (Some(old), Some(new)) = (&self.meta.tab, &mut next.meta.tab)
            && let (Data::Map(a), Data::Map(b)) = (&old.props, &mut new.props)
        {
            for (key, value) in b {
                if *value == Data::Integer(to.into())
                    && a.get(key) == Some(&Data::Integer(from.into()))
                {
                    *value = Data::Integer(from.into());
                    break;
                }
            }
        }
        *self == next
    }
}

/// Where a mod asks to be placed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    /// The region the shell draws this mod in, if any.
    pub region: Option<String>,
    /// Position within the region; lower comes first, then by name.
    pub order: i64,
    pub title: Option<String>,
    /// Offered as a kind of tab: tab bars mount an instance of it per tab.
    pub tab: Option<TabKind>,
    /// Sanitized `tab.props` kept for a confined received mod, outside `app.kinds`.
    pub received_props: Option<Data>,
    /// The size of its own window (`window = { size, min_size }`), when it
    /// opens in one.
    pub window: Option<ModWindowSize>,
}

/// What `main.luau` returns: `mod { init, update, view, ... }`; or, for a
/// component that keeps state, its `init`, `update` and `build`.
struct Definition {
    init: Option<Function>,
    update: Option<Function>,
    /// A component's last sends, as its instance is no longer drawn.
    leave: Option<Function>,
    view: Function,
    /// A component's `build(props, state, app)`, called in place of a mod's
    /// `view(state, app, props)`.
    component: bool,
    /// Topics it hears: names, or prefixes ending in `*`.
    subscribe: Vec<String>,
    /// Required string fields by exact topic, checked before cloning a delivery.
    #[cfg(feature = "moondata")]
    subscribe_where: BTreeMap<String, BTreeMap<String, String>>,
    /// Rules for what this mod draws, read when it renders so color names
    /// follow the current stylesheet.
    styles: Option<Value>,
    /// The window the shell asks for; a mod's `window` is the size of its
    /// own, in [`Meta`].
    window: Option<Chrome>,
    /// The shell's menus and About panel; `main.luau` only, too.
    menus: Option<Menus>,
    desktop: Option<crate::request::Desktop>,
    about: Option<About>,
    /// Keys it takes anywhere in the window, while nothing nearer the
    /// keystroke (an overlay, a text field, a terminal) does.
    keys: Keys,
    /// Sent with the files or picture pasted while no text field or
    /// terminal has focus.
    paste: Option<Data>,
    guarded: Guard,
    /// What agents may do with it.
    agents: Option<agents::Agents>,
    meta: Meta,
}

impl Definition {
    fn component(lua: &Lua, library: &Library, component: &str) -> Result<Self, Error> {
        let table = library.definition(lua, component)?;
        let update = table.get::<Option<Function>>("update")?;
        if update.is_none() {
            return Err(Error::new(format!(
                "component `{component}` keeps no state (it has no `update`), so it is not mounted with an id"
            )));
        }
        Ok(Self {
            init: table.get("init")?,
            update,
            leave: table.get("leave")?,
            view: table.get("build")?,
            component: true,
            subscribe: table
                .get::<Option<Vec<String>>>("subscribe")?
                .unwrap_or_default(),
            #[cfg(feature = "moondata")]
            subscribe_where: BTreeMap::new(),
            styles: table.get::<Option<Value>>("styles")?,
            window: None,
            menus: None,
            desktop: None,
            about: None,
            keys: Keys::default(),
            paste: None,
            guarded: Guard::of_component(&table.get("guarded")?)?,
            agents: None,
            meta: Meta::default(),
        })
    }

    /// `shell` says how `window` reads: the main window's chrome, or the
    /// size of a mod's own window.
    fn read(value: &Value, cx: &Cx, shell: bool) -> Result<Self, Error> {
        if !matches!(value, Value::Table(_)) {
            return Err(cx.fail("main.luau must return mod { ... }"));
        }
        let fields = Fields::read(value, cx, &[&[
            "init",
            "update",
            "view",
            "region",
            "order",
            "title",
            "styles",
            "window",
            "subscribe",
            "subscribe_where",
            "tab",
            "menus",
            "desktop",
            "about",
            "keys",
            "once",
            "paste",
            "guarded",
            "agents",
        ]])?;
        // Never turn a filtered subscription into an unrestricted one.
        #[cfg(not(feature = "moondata"))]
        if fields.raw("subscribe_where").is_some() {
            return Err(cx.fail("subscribe_where requires the moondata Cargo feature"));
        }
        let guarded = Guard::of_mod(fields.raw("guarded").unwrap_or(&Value::Nil))?;
        let agents: Option<agents::Agents> = fields.get("agents")?;
        if guarded != Guard::Open && agents.as_ref().is_some_and(|agents| agents.view) {
            return Err(cx.fail("agents: a guarded mod offers commands, not its view"));
        }
        Ok(Self {
            init: fields.get("init")?,
            update: fields.get("update")?,
            leave: None,
            view: fields.need("view")?,
            component: false,
            subscribe: fields.get("subscribe")?.unwrap_or_default(),
            #[cfg(feature = "moondata")]
            subscribe_where: fields.get("subscribe_where")?.unwrap_or_default(),
            styles: fields.raw("styles").cloned(),
            window: if shell {
                fields.get("window")?
            } else {
                None
            },
            menus: fields.get("menus")?,
            desktop: fields.get("desktop")?,
            about: fields.get("about")?,
            keys: Keys::from_fields(&fields, false)?,
            paste: fields.get("paste")?,
            guarded,
            agents,
            meta: Meta {
                region: fields.get("region")?,
                order: fields.get("order")?.unwrap_or(0),
                title: fields.get("title")?,
                tab: fields.get("tab")?,
                received_props: None,
                window: if shell {
                    None
                } else {
                    fields.get("window")?
                },
            },
        })
    }
}

/// A message `update` sends on: `{ to = "mod", msg = ... }`.
pub(crate) struct Send {
    pub(crate) to: String,
    pub(crate) msg: Data,
}

impl Read for Send {
    fn read(value: &Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&["to", "msg"]])?;
        Ok(Self {
            to: fields.need("to")?,
            msg: fields.get("msg")?.unwrap_or(Data::Nil),
        })
    }
}

/// Executable code is either a name in the scoped library or mod text.
pub(crate) enum Program<'a> {
    // keep-sorted start
    Component(&'a str),
    Mod(&'a str),
    /// A mod chunk given as text by a `ui.luau`, under its tighter budgets.
    Source(&'a str),
    // keep-sorted end
}

enum Start<'a> {
    Init {
        live: bool,
        previous: Option<&'a Data>,
        restored: bool,
    },
    Replay(&'a Data),
}

pub(crate) struct Module {
    /// Exact loaded text for mods. Stateful component code lives in the library.
    pub(crate) capture_source: Option<Rc<str>>,
    lua: Lua,
    meter: Meter,
    peaks: Option<Peaks>,
    room: Headroom,
    lens: Lens,
    definition: Definition,
    state: Value,
    /// Only calls into this Lua state can change what persistence sees.
    needs_save: bool,
    /// What an instance was mounted with; nil for a mod in its own place.
    props: Value,
    /// What `init` sent, for the workspace to deliver once it is loaded.
    pending: Vec<Send>,
    /// Set when a menu item's check mark followed the state; taken by
    /// [`Module::take_menus_changed`].
    menus_changed: bool,
    /// Retained `ui.list` row closures and bounded row cache from the last view.
    lists: list_rows::ListRows,
    checked: node::CheckedRows,
    /// Whose code it runs, and so what its views may draw and see.
    origin: Origin,
}

impl Module {
    pub(crate) fn has_loaded_component(&self, name: &str) -> Result<bool, Error> {
        crate::component::has_loaded(&self.lua, name)
    }

    pub(crate) fn loaded_components(&self) -> Result<Vec<String>, Error> {
        crate::component::loaded_names(&self.lua)
    }

    /// Runs `source` and its `init`. `previous` is the state the module had
    /// before a reload, so an edit does not lose what the user was doing,
    /// or, when `restored`, what an earlier run saved.
    pub(crate) fn load(
        name: &str,
        source: &str,
        previous: Option<&Data>,
        restored: bool,
        props: Option<&Data>,
        library: &Library,
    ) -> Result<Self, Error> {
        Self::start(
            name,
            Program::Mod(source),
            Start::Init {
                live: true,
                previous,
                restored,
            },
            props,
            library,
        )
    }

    /// An instance of the component `component`, which keeps state: it has
    /// `update`, and its `build` takes `(props, state, app)`.
    pub(crate) fn load_component(
        name: &str,
        component: &str,
        previous: Option<&Data>,
        restored: bool,
        props: Option<&Data>,
        library: &Library,
    ) -> Result<Self, Error> {
        Self::start(
            name,
            Program::Component(component),
            Start::Init {
                live: true,
                previous,
                restored,
            },
            props,
            library,
        )
    }

    /// A `ui.luau` component from `source`, under [`crate::luau_mount`]'s
    /// budgets, with no props and nothing restored.
    pub(crate) fn load_source(name: &str, source: &str, library: &Library) -> Result<Self, Error> {
        let start = Start::Init {
            live: true,
            previous: None,
            restored: false,
        };
        Self::start(name, Program::Source(source), start, None, library)
    }

    /// A reload in a silent VM. Its initializer runs against a private copy
    /// of the current state. The caller checks for sends before installation.
    pub(crate) fn stage(
        name: &str,
        source: &str,
        state: &Data,
        props: &Data,
        library: &Library,
    ) -> Result<Self, Error> {
        Self::start(
            name,
            Program::Mod(source),
            Start::Init {
                live: false,
                previous: Some(state),
                restored: false,
            },
            Some(props),
            library,
        )
    }

    pub(crate) fn interface(&self) -> Interface {
        let d = &self.definition;
        Interface {
            init: d.init.is_some(),
            update: d.update.is_some(),
            subscribe: d.subscribe.clone(),
            #[cfg(feature = "moondata")]
            subscribe_where: d.subscribe_where.clone(),
            window: d.window,
            menus: d.menus.clone(),
            desktop: d.desktop.clone(),
            about: d.about.clone(),
            keys: d.keys.clone(),
            paste: d.paste.clone(),
            agents: d.agents.as_ref().map(agents::Agents::contract),
            meta: d.meta.clone(),
        }
    }

    /// A new VM with plain data installed directly. Running init here could
    /// change both the state and props, as well as queueing messages.
    pub(crate) fn replay(
        name: &str,
        program: Program<'_>,
        state: &Data,
        props: &Data,
        library: &Library,
    ) -> Result<Self, Error> {
        Self::start(name, program, Start::Replay(state), Some(props), library)
    }

    fn start(
        name: &str,
        program: Program<'_>,
        start: Start<'_>,
        props: Option<&Data>,
        library: &Library,
    ) -> Result<Self, Error> {
        // Match the source chunk loaded by Library::load for both live and
        // replayed instances. Only logging and peaks use the instance key.
        let (memory, chunk, meter) = match program {
            Program::Mod(_) => (vm::MEMORY, Cow::Borrowed(name), Meter::default()),
            Program::Source(_) => (
                crate::luau_mount::MEMORY,
                Cow::Borrowed(name),
                Meter::limited(crate::luau_mount::INTERRUPTS),
            ),
            Program::Component(component) => (
                vm::SMALL_MEMORY,
                Cow::Owned(format!("components/{component}")),
                Meter::default(),
            ),
        };
        let origin = Origin::of(name);
        let live = matches!(start, Start::Init { live: true, .. });
        let lua = vm::open_with_log(&chunk, &meter, library, memory, live.then_some(name))?;
        let (definition, capture_source) = match program {
            Program::Mod(source) | Program::Source(source) => {
                let (chunk, source) = vm::text_with_source(&lua, source, name);
                let value = chunk.eval::<Value>()?;
                let definition = Definition::read(&value, &Cx::root(&NO_NAMES), name == SHELL)?;
                if definition.desktop.is_some() && name != SHELL {
                    return Err(Error::new("desktop: only the shell (main.luau) sets it"));
                }
                if (definition.menus.is_some() || definition.about.is_some()) && name != SHELL {
                    return Err(Error::new(
                        "menus and about: only the shell (main.luau) sets them",
                    ));
                }
                (definition, Some(source))
            },
            Program::Component(component) => {
                (Definition::component(&lua, library, component)?, None)
            },
        };
        let definition = definition.confined(origin);
        let peaks = live.then(|| Peaks::new(name, memory, meter.limit()));
        let read_peaks = || record_peaks(peaks.as_ref(), &lua, &meter);
        // Loading ran its top level, on a count `init` starts over.
        read_peaks();
        let previous = match start {
            Start::Init { previous: None, .. } => Value::Nil,
            Start::Init {
                previous: Some(state),
                ..
            }
            | Start::Replay(state) => state.to_lua(&lua)?,
        };
        let props = match props {
            Some(props) => props.to_lua(&lua)?,
            None => Value::Nil,
        };
        // `init` returns the state, and optionally sends, as `update` does:
        // a tab bar announces its tabs as it starts.
        let (state, pending) = match (start, &definition.init) {
            (Start::Init { restored, .. }, Some(init)) => {
                meter.reset();
                let (state, sends) = init
                    .call::<(Value, Value)>((previous, props.clone(), restored))
                    .inspect(|_| read_peaks())
                    .map_err(|error| Error::from(error).context("init"))?;
                let sends = Option::<Vec<Send>>::read(&sends, &Cx::root(&NO_NAMES).key("sends"))
                    .map_err(|error| error.context("init"))?;
                (state, sends.unwrap_or_default())
            },
            _ => (previous, Vec::new()),
        };
        let mut module = Self {
            lens: Lens::new(&lua, capture_source.as_deref(), origin)?,
            capture_source,
            pending,
            lua,
            meter,
            peaks,
            room: Headroom::new(memory),
            definition,
            state,
            needs_save: true,
            props,
            menus_changed: false,
            lists: list_rows::ListRows::default(),
            checked: node::CheckedRows::default(),
            origin,
        };
        module.mark_menus();
        module.menus_changed = false;
        Ok(module)
    }

    /// Ticks each menu item whose `checked` values the state now has.
    fn mark_menus(&mut self) {
        let Some(menus) = &mut self.definition.menus else {
            return;
        };
        for menu in &mut menus.0 {
            for entry in &mut menu.items {
                let crate::MenuEntry::Item(item) = entry else {
                    continue;
                };
                let Some(check) = &item.check else {
                    continue;
                };
                let on = match &self.state {
                    Value::Table(state) => check.iter().all(|(key, want)| {
                        state
                            .raw_get::<Value>(key.as_str())
                            .ok()
                            .and_then(|value| Data::read(&value).ok())
                            .is_some_and(|value| &value == want)
                    }),
                    Value::UserData(ud) => ud
                        .borrow::<crate::data::proxy::DataProxy>()
                        .ok()
                        .is_some_and(|proxy| {
                            check.iter().all(|(key, want)| {
                                proxy.data().and_then(|d| d.get(key)) == Some(want)
                            })
                        }),
                    _ => false,
                };
                if on != item.checked {
                    item.checked = on;
                    self.menus_changed = true;
                }
            }
        }
    }

    /// Whether a check mark changed since the last call.
    pub(crate) fn take_menus_changed(&mut self) -> bool {
        std::mem::take(&mut self.menus_changed)
    }

    /// The topic patterns it hears, as written: names, or prefixes ending
    /// in `*`.
    pub(crate) fn subscriptions(&self) -> &[String] {
        &self.definition.subscribe
    }

    #[cfg(not(feature = "moondata"))]
    pub(crate) fn accepts_topic(&self, name: &str, _: &Data) -> bool {
        self.subscribes(name)
    }

    /// A nonmatching publication does not run update or dirty the view.
    #[cfg(feature = "moondata")]
    pub(crate) fn accepts_topic(&self, name: &str, value: &Data) -> bool {
        if !self.subscribes(name) {
            return false;
        }
        let Some(fields) = self.definition.subscribe_where.get(name) else {
            return true;
        };
        fields.iter().all(|(key, expected)| {
            matches!(value.get(key), Some(Data::String(actual)) if actual == expected)
        })
    }

    /// Whether it hears the topic `name`: listed by name, or under a prefix
    /// ending in `*` (`tabs/*`).
    pub(crate) fn subscribes(&self, name: &str) -> bool {
        self.definition
            .subscribe
            .iter()
            .any(|pattern| match pattern.strip_suffix('*') {
                Some(prefix) => name.starts_with(prefix),
                None => pattern == name,
            })
    }

    /// Inspect initialization destinations before installing a staged mod.
    pub(crate) fn pending(&self) -> &[Send] {
        &self.pending
    }

    /// What `init` sent and is not yet delivered.
    pub(crate) fn take_pending(&mut self) -> Vec<Send> {
        std::mem::take(&mut self.pending)
    }

    /// What the instance is drawn with now, for its next `update` and view.
    pub(crate) fn set_props(&mut self, props: &Data) -> Result<(), Error> {
        self.props = props.to_lua(&self.lua)?;
        Ok(())
    }

    pub(crate) fn meta(&self) -> &Meta {
        &self.definition.meta
    }

    /// The window the shell asks for, if it says.
    pub(crate) fn window(&self) -> Option<Chrome> {
        self.definition.window
    }

    pub(crate) fn desktop_commands(&self) -> &[crate::DesktopCommand] {
        self.definition
            .desktop
            .as_ref()
            .map_or(&[], |desktop| &desktop.commands)
    }

    pub(crate) fn desktop_components(&self) -> &[crate::DesktopComponent] {
        self.definition
            .desktop
            .as_ref()
            .map_or(&[], |desktop| &desktop.components)
    }

    /// The menus the shell asks for.
    pub(crate) fn menus(&self) -> &[AppMenu] {
        self.definition.menus.as_ref().map_or(&[], |menus| &menus.0)
    }

    /// The keys it takes anywhere in the window.
    pub(crate) fn keys(&self) -> &Keys {
        &self.definition.keys
    }

    /// Who may message it.
    pub(crate) fn guarded(&self) -> Guard {
        self.definition.guarded
    }

    /// What it hears a paste of files or a picture as.
    pub(crate) fn paste(&self) -> Option<&Data> {
        self.definition.paste.as_ref()
    }

    /// What the shell's About panel says.
    pub(crate) fn about(&self) -> Option<&About> {
        self.definition.about.as_ref()
    }

    /// Runs `update(state, msg)`. It returns the new state, or nothing to
    /// keep the state it changed in place, and optionally a list of sends.
    pub(crate) fn update(&mut self, msg: &Data) -> Result<Vec<Send>, Error> {
        let Some(update) = &self.definition.update else {
            return Ok(Vec::new());
        };
        // Even a throwing update can have mutated its table in place.
        self.needs_save = true;
        self.meter.reset();
        self.room.make(&self.lua);
        let (state, sends) = update
            .call::<(Value, Value)>((
                self.state.clone(),
                msg.to_lua(&self.lua)?,
                self.props.clone(),
            ))
            .inspect(|_| self.read_peaks())
            .map_err(|error| Error::from(error).context("update"))?;
        if !state.is_nil() {
            self.state = state;
        }
        self.mark_menus();
        let sends = Option::<Vec<Send>>::read(&sends, &Cx::root(&NO_NAMES).key("sends"))
            .map_err(|error| error.context("update"))?;
        Ok(sends.unwrap_or_default())
    }

    /// Runs a component's `leave(state, props)`, as its instance is dropped:
    /// what it returns is sent, and its state stays as it was saved.
    pub(crate) fn leave(&self) -> Result<Vec<Send>, Error> {
        let Some(leave) = &self.definition.leave else {
            return Ok(Vec::new());
        };
        self.meter.reset();
        let sends = leave
            .call::<Value>((self.state.clone(), self.props.clone()))
            .inspect(|_| self.read_peaks())
            .map_err(|error| Error::from(error).context("leave"))?;
        Option::<Vec<Send>>::read(&sends, &Cx::root(&NO_NAMES).key("sends"))
            .map(Option::unwrap_or_default)
            .map_err(|error| error.context("leave"))
    }

    /// Runs `view(state, app)`, retains each `ui.list`'s row closure for
    /// scoped scroll refreshes, and returns the checked tree, non-fatal
    /// problems, and the keys of `app` read.
    pub(crate) fn render_view(
        &mut self,
        app: &Rc<AppData>,
        sheet: &Stylesheet,
        windows: &BTreeMap<String, ListWindow>,
        strict: bool,
        previous: Option<&mut Node>,
    ) -> Result<(Node, Vec<Error>, Reads), Error> {
        self.needs_save = true;
        self.lists.clear();
        let checked = std::mem::take(&mut self.checked);
        let previous = previous.map(|view| (view, checked));
        let tree = self.run_view(app)?;
        // A list's rows are built as it is read, and may read `app` too.
        let read = node::read_view(&tree, sheet, windows, strict, self.origin, previous)
            .map_err(|error| error.context("view"))?;
        self.lens.fields.finish(read.lists.is_empty());
        self.checked = read.checked;
        self.read_peaks();
        let problems = self
            .lists
            .replace(read.base_problems, read.lists, read.total_nodes);
        Ok((read.node, problems, self.lens.reads()))
    }

    /// Evaluates only newly entering rows for `list` (`id`) in `window` and
    /// splices them into `list` in place, without re-running `view(state, app)`.
    /// Returns `None` when `id` is not retained so the caller can fall back to
    /// a full view render.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn update_list_window(
        &mut self,
        id: &str,
        window: ListWindow,
        windows: &BTreeMap<String, ListWindow>,
        list: &mut List,
        app: &Rc<AppData>,
        sheet: &Stylesheet,
        strict: bool,
    ) -> Option<Result<(ListRefresh, Reads), Error>> {
        self.room.make(&self.lua);
        let lua = &self.lua;
        let meter = &self.meter;
        let peaks = &self.peaks;
        let lens = &self.lens;
        // Retained row closures can capture the state table too.
        self.needs_save = true;
        let result = self.lists.update(
            id,
            window,
            windows,
            list,
            sheet,
            strict,
            self.origin,
            || {
                meter.reset();
                lens.set_app(app);
            },
            || record_peaks(peaks.as_ref(), lua, meter),
        )?;
        if matches!(result, Ok(ListRefresh::Updated { .. })) {
            self.checked.scrolled(list);
        }
        Some(result.map(|refresh| (refresh, lens.reads())))
    }

    /// Combined non-fatal view problems across non-list nodes and active list
    /// windows, after a scoped list refresh changed diagnostics.
    pub(crate) fn list_problems(&self) -> Vec<Error> {
        self.lists.all_problems()
    }

    /// Runs `view(state, app)` and checks the tree it returns without altering
    /// retained list closures, for conformance tests.
    #[cfg(test)]
    pub(crate) fn view(
        &self,
        app: &Rc<AppData>,
        sheet: &Stylesheet,
        windows: &BTreeMap<String, ListWindow>,
        strict: bool,
    ) -> Result<(Node, Vec<Error>, Reads), Error> {
        let tree = self.run_view(app)?;
        // A list's rows are built as it is read, and may read `app` too.
        let (node, problems) = node::read(&tree, sheet, windows, strict, self.origin)
            .map_err(|error| error.context("view"))?;
        self.read_peaks();
        Ok((
            node,
            problems
                .into_iter()
                .map(|problem| problem.context("view"))
                .collect(),
            self.lens.reads(),
        ))
    }

    /// Runs `view(state, app)`, or a component's `build`, and returns the
    /// table as it built it, unread.
    fn run_view(&self, app: &Rc<AppData>) -> Result<Value, Error> {
        self.meter.reset();
        self.room.make(&self.lua);
        let app = self.lens.open(&self.lua, app)?;
        let call = if self.definition.component {
            self.definition
                .view
                .call::<Value>((self.props.clone(), self.state.clone(), app))
        } else {
            self.definition
                .view
                .call::<Value>((self.state.clone(), app, self.props.clone()))
        };
        call.map_err(|error| Error::from(error).context("view"))
    }

    /// The view's table as it built it, for the conformance tests, which
    /// compare it with what another host's view builds.
    #[cfg(test)]
    pub(crate) fn raw_view(&self, app: &Rc<AppData>) -> Result<Value, Error> {
        self.run_view(app)
    }

    /// Notes how much of its limits the call that just ended came to use.
    fn read_peaks(&self) {
        record_peaks(self.peaks.as_ref(), &self.lua, &self.meter);
    }

    /// The mod's own `styles`, read against the stylesheet's names.
    pub(crate) fn rules(&self, sheet: &Stylesheet) -> Result<Rules, Error> {
        let cx = Cx::root(sheet.names()).key("styles");
        Ok(
            Option::<Rules>::read(self.definition.styles.as_ref().unwrap_or(&Value::Nil), &cx)?
                .unwrap_or_default(),
        )
    }

    /// The last app table backing the lens, including any scoped window.
    pub(crate) fn capture_app(&self) -> Rc<AppData> {
        self.lens.app.borrow().clone()
    }

    /// Includes reads through retained app tables since the last draw.
    /// Compare in place before the next Lens::open resets the read set.
    pub(crate) fn capture_reads_match(&self, expected: &Reads) -> bool {
        &*self.lens.reads.borrow() == expected
    }

    pub(crate) fn props(&self) -> Result<Data, Error> {
        Data::read(&self.props)
    }

    /// Read only a named field, without invoking a module's metatable.
    pub(crate) fn state_field(&self, key: &str) -> Option<Data> {
        let value = self.state.as_table()?.raw_get::<Value>(key).ok()?;
        Data::read(&value).ok()
    }

    /// Skip conversion for modules untouched since the previous save. A
    /// failed read stays pending; inspecting state never consumes this flag.
    pub(crate) fn state_for_save(&mut self) -> Option<Result<Data, Error>> {
        if !self.needs_save {
            return None;
        }
        let state = self.state();
        self.needs_save = state.is_err();
        Some(state)
    }

    /// The state as plain data, to carry over a reload; an error when it
    /// holds something that cannot cross, such as a function.
    pub(crate) fn state(&self) -> Result<Data, Error> {
        Data::read(&self.state)
    }
}

fn record_peaks(peaks: Option<&Peaks>, lua: &Lua, meter: &Meter) {
    if let Some(peaks) = peaks {
        peaks.read(lua.used_memory(), meter.used());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "module/tests.rs"]
mod tests;
