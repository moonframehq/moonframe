//! The sandboxed Luau state each module runs in: `moonkit-luau`'s, with only
//! the safe standard libraries, a memory limit, and an instruction budget per
//! call, and globals frozen once `ui`, `mod`, `style`, `component`, `use`, and
//! `log` are in place.

mod ahead;
pub(crate) use ahead::compile_ahead;

use {
    crate::component::Library,
    mlua::{
        Lua, Value, Variadic,
        chunk::{Chunk, ChunkMode, Compiler},
    },
    moonkit_luau::{Limits, Policy},
    std::{
        cell::{Cell, RefCell},
        collections::{HashMap, VecDeque},
        num::NonZeroUsize,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const PRELUDE: &str = include_str!("prelude.luau");

/// Luau's interrupt checks per call: one per loop iteration and call, roughly.
pub(crate) const INTERRUPTS: u64 = 10_000_000;
/// The memory a mod's state may use.
pub(crate) const MEMORY: usize = 64 * 1024 * 1024;

/// The memory a component instance, preview, or stylesheet may use. A view
/// may hold up to 256 instances, each a state of its own; at a mod's limit
/// they could take 16 GiB between them before any one ran out.
pub(crate) const SMALL_MEMORY: usize = 8 * 1024 * 1024;

/// Counts interrupt checks; reset before each call so each gets the whole
/// budget, [`INTERRUPTS`] unless made [`limited`](Self::limited).
#[derive(Clone, Debug)]
pub(crate) struct Meter(moonkit_luau::Meter, u64);

impl Default for Meter {
    fn default() -> Self {
        Self::limited(INTERRUPTS)
    }
}

impl Meter {
    /// A meter that stops a call after `limit` checks.
    pub(crate) fn limited(limit: u64) -> Self {
        Self(moonkit_luau::Meter::default(), limit)
    }

    pub(crate) fn reset(&self) {
        self.0.reset();
    }

    /// The checks used since the last [`reset`](Self::reset).
    pub(crate) fn used(&self) -> u64 {
        self.0.used()
    }

    /// The checks one call may use.
    pub(crate) fn limit(&self) -> u64 {
        self.1
    }
}

/// A sealed state for the module `name`, ready to load its source, with
/// `library`'s components to `use`, and `memory` bytes to use.
pub(crate) fn open(
    name: &str,
    meter: &Meter,
    library: &Library,
    memory: usize,
) -> mlua::Result<Lua> {
    open_with_log(name, meter, library, memory, Some(name))
}

/// Replay runs the same sandbox without a channel for logging private data.
pub(crate) fn open_with_log(
    name: &str,
    meter: &Meter,
    library: &Library,
    memory: usize,
    log_name: Option<&str>,
) -> mlua::Result<Lua> {
    let Some(limit) = NonZeroUsize::new(memory) else {
        return Err(mlua::Error::runtime("a state needs a memory limit"));
    };
    let limits = Limits {
        interrupts: meter.limit(),
        memory: limit,
    };
    let lua = moonkit_luau::open(limits, Policy::Interactive, &meter.0)?;
    // Disable Luau fastcalls that handle userdata inline without bailing out
    // to our wrapped globals (`DataProxy` masquerades as a read-only table).
    lua.set_compiler(compiler());
    let globals = lua.globals();
    if log_name.is_none() {
        globals.raw_set("warn", Value::Nil)?;
    }
    // Give element constructors the native checks for ordinary tables.
    // Only the trusted prelude gets them. Mods see the proxy-aware library.
    let raw_type = globals.get::<mlua::Function>("type")?;
    let table = globals.get::<mlua::Table>("table")?;
    let raw_isfrozen = table.get::<mlua::Function>("isfrozen")?;
    let raw_clone = table.get::<mlua::Function>("clone")?;
    crate::data::proxy::install(&lua, memory)?;

    let (ui, define, style, component, send): (Value, Value, Value, Value, Value) =
        text(&lua, PRELUDE, "prelude").call((
            caller_line(&lua, name)?,
            raw_type,
            raw_isfrozen,
            raw_clone,
            record_guard(&lua, name)?,
            crate::WidthDecision::recorder(&lua)?,
        ))?;
    globals.raw_set("ui", ui)?;
    globals.raw_set("mod", define)?;
    globals.raw_set("style", style)?;
    globals.raw_set("component", component)?;
    globals.raw_set("send", send)?;
    library.install(&lua)?;
    let log = if let Some(log_name) = log_name {
        logger(&lua, log_name)?
    } else {
        lua.create_function(|_, ()| Ok(()))?
    };
    globals.raw_set("log", log)?;
    meter.reset();
    moonkit_luau::seal(&lua)?;
    Ok(lua)
}

fn logger(lua: &Lua, name: &str) -> mlua::Result<mlua::Function> {
    let prefix = format!("[{name}]");
    lua.create_function(move |_, values: Variadic<Value>| {
        let line = values
            .iter()
            .map(|value| match value {
                // No more is copied out of Luau than a line can show.
                Value::String(text) => {
                    let bytes = text.as_bytes();
                    String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_LOG * 4)]).into_owned()
                },
                Value::Integer(value) => value.to_string(),
                Value::Number(value) => value.to_string(),
                Value::Boolean(value) => value.to_string(),
                Value::Nil => "nil".to_owned(),
                Value::UserData(ud) if ud.is::<crate::data::proxy::DataProxy>() => {
                    "table".to_owned()
                },
                other => other.type_name().to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" ");
        eprintln!("{prefix} {}", printable(&line));
        Ok(())
    })
}

// Keep the evidence out of mutable Luau fields. A handmade declaration
// or a clone cannot supply its own line. Weak keys let the VM collect a
// discarded declaration. Only explicit opt-ins carry a named boolean and
// its original target. Never retain a callback or an arbitrary state table.
const GUARDS: &str = "moonframe.availability_lines";

fn record_guard(lua: &Lua, name: &str) -> mlua::Result<mlua::Function> {
    let chunk = format!("={name}");
    type Guard = (mlua::Table, Value, Option<mlua::Table>);
    lua.create_function(move |lua, (declaration, guard, input): Guard| {
        let Value::Function(function) = guard else {
            return Ok(());
        };
        let info = function.info();
        let Some(line) = info.line_defined.filter(|&line| line > 0) else {
            return Ok(());
        };
        if info.source.as_deref() != Some(chunk.as_str()) {
            return Ok(());
        }
        let sites = match lua.named_registry_value::<Option<mlua::Table>>(GUARDS)? {
            Some(sites) => sites,
            None => {
                let sites = lua.create_table()?;
                let meta = lua.create_table()?;
                meta.raw_set("__mode", "k")?;
                sites.set_metatable(Some(meta))?;
                lua.set_named_registry_value(GUARDS, &sites)?;
                sites
            },
        };
        if let Some(input) = input {
            input.raw_set("line", line)?;
            sites.raw_set(declaration, input)
        } else {
            sites.raw_set(declaration, line)
        }
    })
}

pub(crate) fn guard_site(value: &Value) -> Option<Value> {
    let Value::Table(declaration) = value else {
        return None;
    };
    let lua = declaration.weak_lua().try_upgrade()?;
    let sites = lua.named_registry_value::<mlua::Table>(GUARDS).ok()?;
    sites.raw_get(declaration).ok()
}

/// Frames looked through for the module's own code.
const MAX_FRAMES: usize = 64;

/// A function giving the line of the module `name`'s source that is running
/// further up the stack: where a `ui` call was made, or, from inside a
/// component, where the module used the component.
fn caller_line(lua: &Lua, name: &str) -> mlua::Result<mlua::Function> {
    let chunk = format!("={name}");
    lua.create_function(move |lua, ()| {
        for level in 1..MAX_FRAMES {
            let frame = lua.inspect_stack(level, |debug| {
                let ours = debug.source().source.as_deref() == Some(chunk.as_str());
                ours.then(|| debug.current_line()).flatten()
            });
            match frame {
                // Past the bottom of the stack.
                None => return Ok(None),
                Some(Some(line)) => return Ok(i64::try_from(line).ok()),
                Some(None) => {},
            }
        }
        Ok(None)
    })
}

/// Longer log lines are cut.
const MAX_LOG: usize = 4096;

/// A log line safe for a terminal: control characters, which could move the
/// cursor or rewrite earlier output, become `?`, and the line is capped.
pub fn printable(line: &str) -> String {
    line.chars()
        .take(MAX_LOG)
        .map(|char| match char {
            '\t' => char,
            char if char.is_control() => '?',
            char => char,
        })
        .collect()
}

/// The compiler every state uses. It leaves out the Luau fastcalls that
/// handle userdata inline without bailing out to our wrapped globals
/// (`DataProxy` masquerades as a read-only table).
fn compiler() -> Compiler {
    Compiler::new().set_disabled_builtins(vec![
        "getmetatable".to_owned(),
        "rawequal".to_owned(),
        "type".to_owned(),
        "typeof".to_owned(),
    ])
}

/// Sources whose bytecode is kept in the per-thread LRU cache.
pub(crate) const MAX_COMPILED: usize = 2048;

/// Maximum combined source and bytecode bytes kept in the per-thread cache.
const MAX_COMPILED_BYTES: usize = 32 * 1024 * 1024;

struct CachedBytecode {
    key: Arc<str>,
    bytecode: Arc<[u8]>,
    bytes: usize,
    stamp: u64,
}

/// Bounded LRU cache of compiled Luau bytecode keyed by source text.
/// Evicts least-recently-used entries individually when either the entry count
/// or byte budget is exceeded, rather than clearing the whole cache at once.
struct CompiledCache {
    entries: HashMap<Arc<str>, CachedBytecode>,
    order: VecDeque<(Arc<str>, u64)>,
    bytes: usize,
    tick: u64,
    max_entries: usize,
    max_bytes: usize,
}

impl CompiledCache {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            tick: 0,
            max_entries,
            max_bytes,
        }
    }

    fn peek(&self, source: &str) -> Option<(Arc<str>, Arc<[u8]>)> {
        let entry = self.entries.get(source)?;
        Some((entry.key.clone(), entry.bytecode.clone()))
    }

    fn contains(&self, source: &str) -> bool {
        self.entries.contains_key(source)
    }

    fn get(&mut self, source: &str) -> Option<(Arc<str>, Arc<[u8]>)> {
        let entry = self.entries.get_mut(source)?;
        let key = entry.key.clone();
        let bytecode = entry.bytecode.clone();
        let already_newest = self
            .order
            .back()
            .is_some_and(|(last, stamp)| Arc::ptr_eq(last, &entry.key) && *stamp == entry.stamp);
        if !already_newest {
            self.tick = self.tick.wrapping_add(1);
            let stamp = self.tick;
            entry.stamp = stamp;
            self.order.push_back((key.clone(), stamp));
            self.compact_order();
        }
        Some((key, bytecode))
    }

    fn insert(&mut self, source: Arc<str>, bytecode: Arc<[u8]>) {
        let entry_bytes = source.len().saturating_add(bytecode.len());
        if self.max_entries == 0 || entry_bytes > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(source.as_ref()) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        while self.entries.len() >= self.max_entries
            || self.bytes.saturating_add(entry_bytes) > self.max_bytes
        {
            if !self.evict_one() {
                break;
            }
        }
        self.tick = self.tick.wrapping_add(1);
        let stamp = self.tick;
        self.bytes = self.bytes.saturating_add(entry_bytes);
        self.entries.insert(source.clone(), CachedBytecode {
            key: source.clone(),
            bytecode,
            bytes: entry_bytes,
            stamp,
        });
        self.order.push_back((source, stamp));
        self.compact_order();
    }

    fn evict_one(&mut self) -> bool {
        while let Some((old_key, old_stamp)) = self.order.pop_front() {
            if self
                .entries
                .get(&old_key)
                .is_some_and(|current| current.stamp == old_stamp)
                && let Some(removed) = self.entries.remove(&old_key)
            {
                self.bytes = self.bytes.saturating_sub(removed.bytes);
                return true;
            }
        }
        false
    }

    fn compact_order(&mut self) {
        let limit = self.entries.len().max(64).saturating_mul(4);
        if self.order.len() <= limit {
            return;
        }
        let entries = &self.entries;
        self.order.retain(|(key, stamp)| {
            entries
                .get(key)
                .is_some_and(|current| current.stamp == *stamp)
        });
    }
}

thread_local! {
    /// Bytecode by the source text it was compiled from, with [`compiler`]:
    /// every state compiles the prelude, and every instance of a mod its
    /// file, so a tab switch would compile both again.
    static COMPILED: RefCell<CompiledCache> =
        RefCell::new(CompiledCache::new(MAX_COMPILED, MAX_COMPILED_BYTES));
    static COMPILE_TIME: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Time spent compiling cache misses on this thread, not running chunks.
pub(crate) fn compile_time() -> Duration {
    COMPILE_TIME.get()
}

/// Only this module can pair compiler output with its exact source.
/// Catalogue workers move bytecode between caches, never a Lua state.
pub(crate) struct CachedChunk {
    source: Arc<str>,
    bytecode: Arc<[u8]>,
}

impl CachedChunk {
    pub(crate) fn get(source: &str) -> Option<Self> {
        let (source, bytecode) = COMPILED.with_borrow(|cache| cache.peek(source))?;
        Some(Self { source, bytecode })
    }

    pub(crate) fn install(self) {
        COMPILED.with_borrow_mut(|cache| {
            if !cache.contains(&self.source) {
                cache.insert(self.source, self.bytecode);
            }
        });
    }
}

/// Live instances and captures retain the same source allocation as the
/// cache key, even when a later load evicts the entry.
struct Compiled {
    source: Arc<str>,
    bytecode: Arc<[u8]>,
}

/// `source`'s bytecode, compiled once; `None` when it does not compile, so
/// the error comes from loading the text as before.
fn compiled(source: &str) -> Option<Compiled> {
    compiled_as(source, || source.into())
}

/// [`compiled`], with the allocation a new cache entry keeps `source` in.
fn compiled_as(source: &str, key: impl FnOnce() -> Arc<str>) -> Option<Compiled> {
    if let Some((source, bytecode)) = COMPILED.with_borrow_mut(|cache| cache.get(source)) {
        return Some(Compiled { source, bytecode });
    }
    let started = Instant::now();
    let result = compiler().compile(source);
    COMPILE_TIME.set(compile_time() + started.elapsed());
    let bytecode: Arc<[u8]> = result.ok()?.into();
    let source = key();
    COMPILED.with_borrow_mut(|cache| cache.insert(source.clone(), bytecode.clone()));
    Some(Compiled { source, bytecode })
}

/// Compiles `source` now, so that running it later on this thread, or on
/// one its [`PreviewCache`] is installed in, does not.
pub(crate) fn compile(source: &str) {
    let _ = compiled(source);
}

#[cfg(test)]
pub(crate) fn clear_compiled_cache() {
    COMPILED.with_borrow_mut(|cache| {
        *cache = CompiledCache::new(MAX_COMPILED, MAX_COMPILED_BYTES);
    });
}

#[cfg(test)]
pub(crate) fn compiled_cache_stats() -> (usize, usize) {
    COMPILED.with_borrow(|cache| (cache.entries.len(), cache.bytes))
}

#[cfg(test)]
pub(crate) fn compile_only(source: &str) -> Option<usize> {
    compiler().compile(source).ok().map(|bytes| bytes.len())
}

/// A watcher can seed a fresh worker from code compiled at registration.
/// Keep the exact source and compiler output together, sharing allocations.
/// Changed text cannot hit these keys. Never carry a Lua value across threads.
#[derive(Clone, Default)]
pub(crate) struct PreviewCache(Arc<HashMap<Arc<str>, Arc<[u8]>>>);

impl PreviewCache {
    pub(crate) fn capture<'a>(sources: impl Iterator<Item = &'a Arc<str>>) -> Self {
        COMPILED.with_borrow(|cache| {
            let entries = sources
                .filter_map(|source| Some((source.clone(), cache.peek(source)?.1)))
                .collect();
            Self(Arc::new(entries))
        })
    }

    pub(crate) fn install(&self) {
        // The window's library already owns the source. Share it with the
        // cache instead of allocating a second copy for every compiled key.
        COMPILED.with_borrow_mut(|cache| {
            for (source, bytecode) in self.0.iter() {
                if !cache.contains(source) {
                    cache.insert(source.clone(), bytecode.clone());
                }
            }
        });
    }
}

/// A table of globals for one chunk: it reads the shared ones, and what it
/// assigns stays its own.
pub(crate) fn own_globals(lua: &Lua) -> mlua::Result<mlua::Table> {
    let globals = lua.create_table()?;
    let meta = lua.create_table()?;
    meta.raw_set("__index", lua.globals())?;
    globals.set_metatable(Some(meta))?;
    Ok(globals)
}

/// A script's source as a chunk named `name` in errors. Never bytecode
/// from a file: Luau bytecode is not verified when loaded, so a file that
/// looks like bytecode could escape the sandbox; in text mode it is a
/// syntax error. What loads as bytecode is what this process compiled from
/// that text, kept so the same text is compiled once ([`compiled`]).
pub(crate) fn text<'a>(lua: &Lua, source: &'a str, name: &str) -> Chunk<'a> {
    text_with_source(lua, source, name).0
}

/// [`text`] for a source its owner keeps, which the cache then shares
/// instead of holding a copy.
pub(crate) fn shared_text<'a>(lua: &Lua, source: &'a Arc<str>, name: &str) -> Chunk<'a> {
    match compiled_as(source, || source.clone()) {
        Some(compiled) => binary(lua, &compiled, name),
        None => moonkit_luau::text(lua, source, name),
    }
}

pub(crate) fn text_with_source<'a>(
    lua: &Lua,
    source: &'a str,
    name: &str,
) -> (Chunk<'a>, Arc<str>) {
    let Some(compiled) = compiled(source) else {
        return (moonkit_luau::text(lua, source, name), source.into());
    };
    (binary(lua, &compiled, name), compiled.source)
}

fn binary(lua: &Lua, compiled: &Compiled, name: &str) -> Chunk<'static> {
    lua.load(compiled.bytecode.to_vec())
        .set_mode(ChunkMode::Binary)
        .set_name(format!("={name}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{CompiledCache, compiled},
        crate::{
            Data,
            component::Library,
            data::{SharedData, proxy::DataProxy},
            vm::{self, Meter},
        },
        mlua::Lua,
        std::sync::Arc,
    };

    #[test]
    fn constructors_preserve_identity_and_source_lines_without_mutating_readonly_props()
    -> mlua::Result<()> {
        let lua = vm::open("props", &Meter::default(), &Library::default(), vm::MEMORY)?;
        let props = DataProxy::new(
            &lua,
            SharedData::new(Data::map([("text", Data::from("proxy"))])),
        )?;
        let source = r#"local proxy = ...
local plain = { "plain" }
local first = ui.text(plain)
local frozen = table.freeze({ "frozen" })
local second = ui.text(frozen)
local third = ui.text(proxy)
assert(first == plain and first.text == "plain" and first.__line == 3)
assert(second ~= frozen and second.text == "frozen" and second.__line == 5)
assert(frozen[1] == "frozen" and frozen.type == nil and frozen.__line == nil)
assert(third ~= proxy and third.text == "proxy" and third.__line == 6)
assert(type(proxy) == "table" and table.isfrozen(proxy))
local kind, freeze = type, table.freeze
assert(kind(nil) == "nil" and kind(false, proxy) == "boolean")
assert(kind(proxy, plain) == "table" and freeze(proxy, plain) == proxy)
assert(select('#', freeze(proxy, plain)) == 1)
assert(not table.isfrozen(plain) and freeze(plain) == plain and table.isfrozen(plain))
assert(not pcall(freeze, plain) and not pcall(freeze, nil) and not pcall(freeze))
assert(not pcall(kind) and not pcall(function() proxy.text = "changed" end))
assert(proxy.type == nil and proxy.__line == nil)
assert(ui.spacer().type == "spacer" and ui.text("label").text == "label")
assert(not pcall(ui.row, "no primary") and not pcall(ui.text, 42))
assert(__caller_line == nil and raw_type == nil and raw_isfrozen == nil and raw_clone == nil)
"#;
        vm::text(&lua, source, "props").call(props)
    }

    #[test]
    fn discarded_disabled_guards_leave_no_registry_entries() -> mlua::Result<()> {
        let lua = vm::open(
            "actions",
            &Meter::default(),
            &Library::default(),
            vm::MEMORY,
        )?;
        let source = r#"local pick = ui.declare_action {
            action = "pick", id = "one", effects = { "send" },
            available = function() return false, "unavailable" end,
        }
        return pick.row({}, ui.row {}).declaration"#;
        let declaration = vm::text(&lua, source, "actions").eval::<mlua::Value>()?;
        lua.gc_collect()?;
        assert_eq!(vm::guard_site(&declaration), Some(mlua::Value::Integer(3)));
        drop(declaration);
        lua.gc_collect()?;
        let sites = lua.named_registry_value::<mlua::Table>(vm::GUARDS)?;
        assert!(sites.is_empty());

        let opted = source
            .replace("effects =", "guard_input = \"pinned\", effects =")
            .replace("pick.row({},", "pick.row(true,");
        let declaration = vm::text(&lua, &opted, "actions").eval::<mlua::Value>()?;
        lua.gc_collect()?;
        assert!(matches!(
            vm::guard_site(&declaration),
            Some(mlua::Value::Table(_))
        ));
        drop(declaration);
        lua.gc_collect()?;
        assert!(sites.is_empty());
        Ok(())
    }

    #[test]
    fn named_click_leaves_shared_controls_alone_and_rejects_conflicts() -> mlua::Result<()> {
        let lua = vm::open(
            "actions",
            &Meter::default(),
            &Library::default(),
            vm::MEMORY,
        )?;
        let source = r#"local shared = table.freeze(ui.button { "Save" })
local first = ui.action("doc.save", "one", shared)
local second = ui.action("doc.save", "two", shared)
assert(first.__line == 1 and first.label == "Save" and first.msg == first.semantic)
assert(first.msg.id == "one" and second.msg.id == "two" and shared.msg == nil)
assert(not pcall(function() first.msg.id = "three" end))
for _, key in { "msg", "semantic", "to", "command", "browser", "window", "copy" } do
    assert(not pcall(ui.action, "doc.save", "id", ui.button { [key] = false }))
end
assert(not pcall(ui.action, "doc.save", "id", ui.text("Save")))
assert(not pcall(ui.action, "doc.save", 42, shared))
"#;
        vm::text(&lua, source, "actions").call(())
    }

    fn bytes(data: &[u8]) -> Arc<[u8]> {
        Arc::from(data)
    }

    #[test]
    fn installing_previews_shares_the_library_source_with_the_cache() {
        let source: Arc<str> = "return 123 -- preview".into();
        let code = compiled(&source).unwrap().bytecode;
        let previews = vm::PreviewCache::capture(std::iter::once(&source));
        vm::clear_compiled_cache();
        previews.install();
        let installed = compiled(&source).unwrap();
        assert!(Arc::ptr_eq(&source, &installed.source));
        assert!(Arc::ptr_eq(&code, &installed.bytecode));
        assert!(!Arc::ptr_eq(
            &code,
            &compiled("return 456").unwrap().bytecode
        ));
    }

    #[test]
    fn components_and_catalogue_workers_share_the_library_source_with_the_cache() {
        let source: Arc<str> = "return 124 -- component".into();
        vm::clear_compiled_cache();
        let worker = source.clone();
        // As a catalogue worker does: compile there, install here.
        let chunk = std::thread::spawn(move || {
            let value: i64 = vm::shared_text(&Lua::new(), &worker, "part")
                .eval()
                .unwrap();
            assert_eq!(value, 124);
            vm::CachedChunk::get(&worker).unwrap()
        })
        .join()
        .unwrap();
        chunk.install();
        assert!(Arc::ptr_eq(&source, &compiled(&source).unwrap().source));
    }

    #[test]
    fn lru_evicts_coldest_entry_and_preserves_hot_entries() {
        let mut cache = CompiledCache::new(3, 1024);
        let a = bytes(b"aa");
        let b = bytes(b"bb");
        let c = bytes(b"cc");
        let d = bytes(b"dd");

        cache.insert(Arc::from("a"), a.clone());
        cache.insert(Arc::from("b"), b.clone());
        cache.insert(Arc::from("c"), c.clone());
        // Touch `a` so `b` becomes the least-recently-used entry.
        let (_, hit) = cache.get("a").unwrap();
        assert!(Arc::ptr_eq(&hit, &a));

        cache.insert(Arc::from("d"), d.clone());
        assert_eq!(cache.entries.len(), 3);
        assert!(cache.get("b").is_none(), "coldest entry must be evicted");
        assert!(Arc::ptr_eq(&cache.get("a").unwrap().1, &a));
        assert!(Arc::ptr_eq(&cache.get("c").unwrap().1, &c));
        assert!(Arc::ptr_eq(&cache.get("d").unwrap().1, &d));
    }

    #[test]
    fn byte_budget_evicts_lru_and_skips_oversized_entries() {
        // Each entry is 1 byte key + 4 bytes value = 5 bytes; budget fits two.
        let mut cache = CompiledCache::new(16, 10);
        cache.insert(Arc::from("a"), bytes(b"1111"));
        cache.insert(Arc::from("b"), bytes(b"2222"));
        assert_eq!(cache.bytes, 10);

        // Touch `a` so `b` is evicted when `c` arrives.
        assert!(cache.get("a").is_some());
        cache.insert(Arc::from("c"), bytes(b"3333"));
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.bytes, 10);
        assert!(cache.get("b").is_none());
        assert!(cache.get("a").is_some());
        assert!(cache.get("c").is_some());

        // An oversized entry must not evict existing cached entries.
        cache.insert(Arc::from("huge"), bytes(&[0u8; 32]));
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.bytes, 10);
        assert!(cache.get("huge").is_none());
        assert!(cache.get("a").is_some());
        assert!(cache.get("c").is_some());

        // Replacing an existing key updates tracked bytes without leaking.
        cache.insert(Arc::from("a"), bytes(b"99"));
        assert_eq!(cache.bytes, 8);
    }

    #[test]
    fn repeated_hits_compact_order_queue() {
        let mut cache = CompiledCache::new(4, 1024);
        cache.insert(Arc::from("a"), bytes(b"1"));
        cache.insert(Arc::from("b"), bytes(b"2"));
        cache.insert(Arc::from("c"), bytes(b"3"));
        for _ in 0..1000 {
            assert!(cache.get("a").is_some());
            assert!(cache.get("b").is_some());
        }
        assert!(cache.order.len() <= 256, "order len {}", cache.order.len());
        // `c` was never touched, so inserting two more evicts `c` first.
        cache.insert(Arc::from("d"), bytes(b"4"));
        cache.insert(Arc::from("e"), bytes(b"5"));
        assert!(cache.get("c").is_none());
        assert!(cache.get("a").is_some());
        assert!(cache.get("b").is_some());
    }

    #[test]
    fn compiled_keeps_past_512_sources_hot_and_leaves_errors_to_text_mode() {
        let hot = "return 42 -- hot_cache_test";
        let first = compiled(hot).unwrap();
        for i in 0..600 {
            let src = format!("return {i} -- cache_pressure_test");
            assert!(compiled(&src).is_some());
        }
        let second = compiled(hot).unwrap();
        assert!(
            Arc::ptr_eq(&first.bytecode, &second.bytecode),
            "hot entry should survive 600 distinct sources without a cache wipe"
        );
        assert!(compiled("return (").is_none());

        // Raw bytecode disguised as source text must never be accepted.
        let lua = Lua::new();
        let raw_bytecode = String::from_utf8_lossy(&first.bytecode);
        assert!(
            vm::text(&lua, &raw_bytecode, "untrusted")
                .eval::<mlua::Value>()
                .is_err()
        );
    }
}
