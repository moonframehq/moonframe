//! Modules: Luau files that share functions, loaded with `require`.
//!
//! - `require("@lib/pan-zoom")` is `lib/pan-zoom.luau`, found over the app's
//!   layers by name as components are. A package's or a miniapp's own `lib`
//!   is found first by the files in its folder, and by no others, so it never
//!   stands in for the app's.
//! - `require("./shell/history")` is a file below the folder of the file that
//!   asks, and never one outside it.
//!
//! A module returns a table, which is frozen. Each Luau state runs a module
//! once, on its first `require`: states share no module, only its source. It
//! runs in the sandbox, budget and rights of the mod that asked.

use {
    super::{Library, Source, sources},
    crate::{Error, style, vm},
    mlua::{Lua, Table, Value},
    std::{
        collections::{BTreeMap, HashMap},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError},
    },
};

type Files = BTreeMap<String, PathBuf>;
type Sources = BTreeMap<String, Arc<Source>>;

/// A state's modules by file: the table each returned, or `false` while it
/// runs.
const LOADED: &str = "moonframe.modules";
/// The names of the modules a state is running, outermost first.
const RUNNING: &str = "moonframe.modules.running";

/// The most modules one state runs, and the longest one's source.
const MOST: usize = 128;
const MAX_SOURCE: usize = 256 * 1024;
/// How many folders down a `./` file may be, and how deep a module's table
/// may go: both far past what a person writes.
const MAX_DEPTH: usize = 8;
const MAX_TABLES: usize = 32;

/// The files under `lib` of an app's [`Roots`](crate::Roots).
#[derive(Debug, Default)]
pub(crate) struct ModuleFiles {
    /// By name, the highest layer's.
    pub(crate) shared: Files,
    /// Each package's or miniapp's own, by its folder.
    pub(crate) own: Vec<(PathBuf, Files)>,
}

/// Which files a `require` may reach.
#[derive(Clone, Debug, Default)]
enum Home {
    /// `@lib` alone: the code came from no file.
    #[default]
    Nowhere,
    /// What the files in this folder may, `./` among them.
    Folder(PathBuf),
}

/// Every module's source, and where the code being loaded comes from.
#[derive(Clone, Debug, Default)]
pub(super) struct Modules {
    shared: Arc<Sources>,
    own: Arc<Vec<(PathBuf, Sources)>>,
    /// `./` files, read as they are first asked for and kept until the app
    /// reloads: the copies of one mod read each once.
    beside: Arc<Mutex<HashMap<PathBuf, Arc<Source>>>>,
    home: Home,
}

/// What each reload finds anew. `./` files are not in it: one that changes
/// reloads the app.
impl PartialEq for Modules {
    fn eq(&self, other: &Self) -> bool {
        self.shared == other.shared && self.own == other.own
    }
}

/// What a `require` asked for.
struct Found {
    source: Arc<Source>,
    /// How errors name it: `lib/pan-zoom`, `./shell/history`.
    label: String,
}

impl Modules {
    pub(super) fn read(files: ModuleFiles) -> Self {
        let read = |files| sources::serial("module", files).collect();
        Self {
            shared: Arc::new(read(files.shared)),
            own: Arc::new(
                files
                    .own
                    .into_iter()
                    .map(|(folder, files)| (folder, read(files)))
                    .collect(),
            ),
            ..Self::default()
        }
    }

    pub(super) fn texts(&self) -> impl Iterator<Item = &Arc<str>> {
        self.shared
            .values()
            .filter_map(|source| source.text.as_ref().ok())
    }

    /// `@lib/<name>` as the files in `home` see it.
    fn lib(&self, name: &str) -> mlua::Result<Found> {
        let own = match &self.home {
            Home::Folder(folder) => self
                .own
                .iter()
                .filter(|(owner, _)| folder.starts_with(owner))
                .max_by_key(|(owner, _)| owner.as_os_str().len())
                .map(|(_, files)| files),
            _ => None,
        };
        let source = own
            .and_then(|own| own.get(name))
            .or_else(|| self.shared.get(name))
            .ok_or_else(|| {
                let mut known: Vec<&str> = self
                    .shared
                    .keys()
                    .chain(own.into_iter().flat_map(Sources::keys))
                    .map(String::as_str)
                    .collect();
                known.sort_unstable();
                known.dedup();
                mlua::Error::runtime(if known.is_empty() {
                    format!("no module `@lib/{name}`: there is no lib/{name}.luau")
                } else {
                    format!("no module `@lib/{name}`; there are: {}", known.join(", "))
                })
            })?;
        Ok(Found {
            source: source.clone(),
            label: format!("lib/{name}"),
        })
    }

    /// The file `./<path>` below `home`, for the file whose own `./` files
    /// errors name after `prefix`.
    fn beside(&self, path: &str, prefix: &str) -> mlua::Result<Found> {
        let Home::Folder(folder) = &self.home else {
            return Err(mlua::Error::runtime(format!(
                "`./{path}` is a file beside the one that asks, and this code has no file"
            )));
        };
        let parts: Vec<&str> = path.split('/').collect();
        if parts.len() > MAX_DEPTH || !parts.iter().all(|part| style::valid_name(part)) {
            return Err(mlua::Error::runtime(format!(
                "`./{path}`: a module's path is folders and a file below the one that asks, \
                 each a-z, 0-9, - and _, without `..` or `.luau`"
            )));
        }
        let mut file = folder.clone();
        file.extend(&parts);
        file.set_extension("luau");
        if file
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|parent| parent == "components")
        {
            return Err(mlua::Error::runtime(format!(
                "`./{path}` is a component: get it with `use`"
            )));
        }
        let mut read = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
        let source = read
            .entry(file)
            .or_insert_with_key(|file| Arc::new(read_beside(folder, file)))
            .clone();
        // A missing file may be there at the next try, before any reload.
        if source.text.is_err() {
            read.remove(&source.path);
        }
        Ok(Found {
            source,
            label: format!("{prefix}{path}"),
        })
    }
}

/// Reads `file`, which no link may lead out of `folder`.
fn read_beside(folder: &Path, file: &Path) -> Source {
    let text = if crate::disk::is_file(file) {
        let real = |path: &Path| path.canonicalize().ok();
        let within = real(folder)
            .zip(real(file))
            .is_some_and(|(folder, file)| file.starts_with(folder));
        if within {
            crate::disk::read_to_string(file)
                .map(Arc::from)
                .map_err(|error| Error::new(format!("cannot read {}: {error}", file.display())))
        } else {
            Err(Error::new(format!(
                "{} is a link out of the folder of the file that asks",
                file.display()
            )))
        }
    } else {
        Err(Error::new(format!(
            "there is no {} (a copy of a mod needs the files beside its main.luau too)",
            file.display()
        )))
    };
    Source {
        path: file.to_owned(),
        text,
    }
}

impl Library {
    pub(crate) fn with_modules(mut self, files: ModuleFiles) -> Self {
        self.modules = Modules::read(files);
        self
    }

    /// This library for the code of the file `path`: `./` is its folder.
    pub(crate) fn at(&self, path: &Path) -> Self {
        let mut library = self.clone();
        library.modules.home = path
            .parent()
            .map_or(Home::Nowhere, |folder| Home::Folder(folder.to_owned()));
        library
    }

    /// The globals of a mod's own code: the state's, and `require`.
    pub(crate) fn mod_globals(&self, lua: &Lua) -> mlua::Result<Table> {
        let globals = vm::own_globals(lua)?;
        self.install_require(lua, &globals, "./")?;
        Ok(globals)
    }

    /// Puts `require` in `globals`, for the file this library is
    /// [`at`](Self::at), whose `./` files errors name after `prefix`.
    pub(super) fn install_require(
        &self,
        lua: &Lua,
        globals: &Table,
        prefix: &str,
    ) -> mlua::Result<()> {
        let (library, prefix) = (self.clone(), prefix.to_owned());
        let require = lua.create_function(move |lua, path: mlua::LuaString| {
            library
                .require(lua, &path.to_string_lossy(), &prefix)
                .map_err(|error| asked_at(lua, error))
        })?;
        globals.raw_set("require", require)
    }

    fn require(&self, lua: &Lua, path: &str, prefix: &str) -> mlua::Result<Table> {
        let found = if let Some(name) = path.strip_prefix("@lib/") {
            self.modules.lib(name)?
        } else if let Some(beside) = path.strip_prefix("./") {
            self.modules.beside(beside, prefix)?
        } else {
            return Err(mlua::Error::runtime(format!(
                "`{path}`: a module is \"@lib/<name>\", from a lib folder, or \"./<path>\", \
                 a file below the folder of the file that asks"
            )));
        };
        self.run(lua, &found)
    }

    /// What the module `found` returned, running it if this state has not.
    fn run(&self, lua: &Lua, found: &Found) -> mlua::Result<Table> {
        let kept = |name: &str| -> mlua::Result<Table> {
            if let Some(table) = lua.named_registry_value::<Option<Table>>(name)? {
                return Ok(table);
            }
            let table = lua.create_table()?;
            lua.set_named_registry_value(name, &table)?;
            Ok(table)
        };
        let (loaded, running) = (kept(LOADED)?, kept(RUNNING)?);
        let (path, label) = (&found.source.path, found.label.as_str());
        let key = path.to_string_lossy();
        match loaded.raw_get::<Value>(key.as_ref())? {
            Value::Table(table) => return Ok(table),
            Value::Boolean(false) => {
                let mut names = Vec::new();
                for name in running.sequence_values::<String>() {
                    names.push(name?);
                }
                let first = names.iter().position(|name| name == label).unwrap_or(0);
                names.push(label.to_owned());
                return Err(mlua::Error::runtime(format!(
                    "modules that need each other: {}",
                    names[first..].join(", which needs ")
                )));
            },
            _ => {},
        }
        let text = found
            .source
            .text
            .as_ref()
            .map_err(|error| mlua::Error::runtime(error.to_string()))?;
        if text.len() > MAX_SOURCE {
            return Err(mlua::Error::runtime(format!(
                "{label} is over {} KB",
                MAX_SOURCE / 1024
            )));
        }
        if loaded.pairs::<Value, Value>().count() >= MOST {
            return Err(mlua::Error::runtime(format!("more than {MOST} modules")));
        }
        loaded.raw_set(key.as_ref(), false)?;
        running.raw_push(label)?;
        let table = self.evaluate(lua, path, text, label);
        running.raw_pop::<Value>()?;
        match &table {
            Ok(table) => loaded.raw_set(key.as_ref(), table)?,
            Err(_) => loaded.raw_set(key.as_ref(), Value::Nil)?,
        }
        table
    }

    fn evaluate(&self, lua: &Lua, path: &Path, text: &str, label: &str) -> mlua::Result<Table> {
        let globals = vm::own_globals(lua)?;
        if asks(text) {
            let folder = label.rfind('/').map_or("./", |end| &label[..=end]);
            self.at(path).install_require(lua, &globals, folder)?;
        }
        let value = vm::text(lua, text, label)
            .set_environment(globals)
            .eval::<Value>()?;
        let Value::Table(table) = value else {
            return Err(mlua::Error::runtime(format!(
                "{label} must return a table of what it shares, not a {}",
                value.type_name()
            )));
        };
        freeze(&table, label, 0)?;
        Ok(table)
    }

    /// Every module under a `lib` that does not load, used or not, with its
    /// file and name: what a check adds to the app's problems.
    pub(crate) fn module_problems(&self) -> Vec<(PathBuf, String, Error)> {
        let every = self
            .modules
            .shared
            .iter()
            .chain(self.modules.own.iter().flat_map(|(_, files)| files));
        every
            .filter_map(|(name, source)| {
                let found = Found {
                    source: source.clone(),
                    label: format!("lib/{name}"),
                };
                let meter = vm::Meter::default();
                vm::open(&found.label, &meter, self, vm::SMALL_MEMORY)
                    .and_then(|lua| self.run(&lua, &found).map(drop))
                    .err()
                    .map(|error| (source.path.clone(), format!("lib/{name}"), error.into()))
            })
            .collect()
    }

    /// Reads the `./` files of every component and module, for a load ahead
    /// of the window's.
    pub(crate) fn read_beside(&self) {
        for source in self.sources.values().chain(self.modules.shared.values()) {
            if let Ok(text) = &source.text {
                read_beside_of(&source.path, text, 0);
            }
        }
    }

    /// The names after `@lib/` that any of the app's files may ask for.
    pub(crate) fn module_names(&self) -> impl Iterator<Item = &str> {
        self.modules.shared.keys().map(String::as_str)
    }
}

/// Whether the code `text` can ask for a module. Only then is it given
/// `require`: most files never do, and each state would pay for it.
pub(crate) fn asks(text: &str) -> bool {
    text.contains("require")
}

/// Reads the `./` files the file `path`, holding `text`, names in a
/// `require`, and theirs, so that loading it finds them read. One this
/// misses, or reads for nothing, costs only the read.
pub(crate) fn read_beside_of(path: &Path, text: &str, depth: usize) {
    let Some(folder) = path.parent().filter(|_| depth < MAX_DEPTH) else {
        return;
    };
    for (at, _) in text.match_indices("require") {
        let rest = text[at + "require".len()..].trim_start_matches(['(', ' ', '\t']);
        let Some(named) = rest
            .strip_prefix(['"', '\''])
            .and_then(|rest| rest.strip_prefix("./"))
            .and_then(|rest| rest.split(['"', '\'']).next())
            .filter(|named| named.split('/').all(style::valid_name))
        else {
            continue;
        };
        let file = folder.join(named).with_extension("luau");
        if crate::disk::is_file(&file)
            && let Ok(text) = crate::disk::read_to_string(&file)
        {
            read_beside_of(&file, &text, depth + 1);
        }
    }
}

/// `error`, naming the line that called `require`.
fn asked_at(lua: &Lua, error: mlua::Error) -> mlua::Error {
    // A module's own error, or one that has its line, is told as it is.
    let mlua::Error::RuntimeError(message) = &error else {
        return error;
    };
    let line = lua.inspect_stack(1, |debug| {
        let source = debug.source().source?;
        let line = debug.current_line()?;
        Some(format!("{}:{line}", source.trim_start_matches('=')))
    });
    match line.flatten() {
        Some(line) => mlua::Error::runtime(format!("{line}: {message}")),
        None => error,
    }
}

/// Freezes `table` and the tables in it, so no user of a module changes it
/// for another.
fn freeze(table: &Table, label: &str, depth: usize) -> mlua::Result<()> {
    if table.is_readonly() {
        return Ok(());
    }
    if depth == MAX_TABLES {
        return Err(mlua::Error::runtime(format!(
            "{label} returns tables more than {MAX_TABLES} deep"
        )));
    }
    table.set_readonly(true);
    table.for_each(|_: Value, value: Value| match value {
        Value::Table(inner) => freeze(&inner, label, depth + 1),
        _ => Ok(()),
    })
}
