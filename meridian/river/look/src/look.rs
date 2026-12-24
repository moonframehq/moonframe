use {
    crate::shape::{Hit, Kind, Shape},
    mlua::{Function, Lua, LuaOptions, StdLib, Table, Value, VmState},
    std::{
        cell::Cell,
        fmt, fs,
        path::{Component, Path, PathBuf},
        rc::Rc,
        time::{Duration, Instant},
    },
};

const MAX_SHAPES: usize = 4_096;
const MAX_VISITS: usize = MAX_SHAPES * 8;
const MAX_DEPTH: usize = 8;
const MAX_SOURCE: u64 = 1024 * 1024;
const MEMORY: usize = 64 * 1024 * 1024;
// A look draws between frames. One that loops forever must not hang the desktop.
const BUDGET: Duration = Duration::from_millis(250);

struct Budget<'a>(&'a Cell<Option<Instant>>);

impl<'a> Budget<'a> {
    fn arm(deadline: &'a Cell<Option<Instant>>) -> Self {
        deadline.set(Some(Instant::now() + BUDGET));
        Self(deadline)
    }
}

impl Drop for Budget<'_> {
    fn drop(&mut self) {
        self.0.set(None);
    }
}

#[derive(Debug)]
pub struct Error(String);

impl Error {
    pub(crate) fn new(message: String) -> Self {
        Self(message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<mlua::Error> for Error {
    fn from(err: mlua::Error) -> Self {
        Self(err.to_string())
    }
}

/// Space a look draws around a window's content, plus its shadow outside that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub shadow: i32,
}

/// Shapes in paint order and clickable areas, the last one on top.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub shapes: Vec<Shape>,
    pub hits: Vec<Hit>,
}

impl Drawing {
    pub fn hit(&self, x: f32, y: f32) -> Option<&str> {
        let hit = self.hits.iter().rev().find(|h| h.contains(x, y))?;
        Some(&hit.name)
    }

    pub fn uses_image(&self, src: &str) -> bool {
        self.shapes
            .iter()
            .any(|shape| matches!(&shape.kind, Kind::Image { src: name, .. } if name == src))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub title: String,
    pub app: String,
    pub active: bool,
}

/// One frame. Sizes are the outer frame, without the shadow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowInfo {
    pub width: i32,
    pub height: i32,
    pub focused: bool,
    pub tabs: Vec<Tab>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub running: bool,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenInfo {
    pub width: i32,
    pub height: i32,
    pub name: String,
    /// From one, so a look can give each screen its own wallpaper.
    pub index: usize,
    pub front: bool,
    pub apps: Vec<App>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelInfo {
    pub time: String,
    pub screens: Vec<String>,
    pub front: String,
    pub apps: Vec<App>,
}

pub struct Look {
    lua: Lua,
    folder: PathBuf,
    module: Table,
    deadline: Rc<Cell<Option<Instant>>>,
    pub name: String,
    pub frame: Frame,
    /// Height of a screen's own bar. Windows open below it.
    pub bar: i32,
    /// Whether windows can share one frame as tabs.
    pub stack: bool,
}

/// A file inside the look's folder. Looks are shared, so never leave it.
pub(crate) fn inside(folder: &Path, name: &str) -> Result<PathBuf, Error> {
    let path = Path::new(name);
    if name.is_empty()
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(Error(format!("{name:?} must stay in the look's folder")));
    }
    let root = folder
        .canonicalize()
        .map_err(|err| Error(format!("{}: {err}", folder.display())))?;
    let file = root
        .join(path)
        .canonicalize()
        .map_err(|err| Error(format!("{name}: {err}")))?;
    if !file.starts_with(&root) {
        return Err(Error(format!("{name:?} must stay in the look's folder")));
    }
    Ok(file)
}

fn source(folder: &Path, name: &str) -> Result<String, Error> {
    let path = inside(folder, name)?;
    let fail = |err: std::io::Error| Error(format!("{name}: {err}"));
    if fs::metadata(&path).map_err(fail)?.len() > MAX_SOURCE {
        return Err(Error(format!("{name} is too large")));
    }
    fs::read_to_string(&path).map_err(fail)
}

fn collect(
    value: &Table,
    dx: f32,
    dy: f32,
    depth: usize,
    visits: &mut usize,
    out: &mut Drawing,
) -> mlua::Result<()> {
    if depth > MAX_DEPTH {
        return Err(mlua::Error::runtime("shapes are nested too deeply"));
    }
    if *visits >= MAX_VISITS {
        return Err(mlua::Error::runtime("too many shapes"));
    }
    *visits += 1;
    if value.contains_key("kind")? {
        if out.shapes.len() == MAX_SHAPES {
            return Err(mlua::Error::runtime("too many shapes"));
        }
        let (shape, hit) = Shape::read(value, dx, dy)?;
        out.shapes.push(shape);
        out.hits.extend(hit);
        return Ok(());
    }
    // A plain list is a group. Its x and y move everything in it.
    let x = dx + value.get::<Option<f32>>("x")?.unwrap_or(0.0);
    let y = dy + value.get::<Option<f32>>("y")?.unwrap_or(0.0);
    for child in value.sequence_values::<Value>() {
        if *visits >= MAX_VISITS {
            return Err(mlua::Error::runtime("too many shapes"));
        }
        match child? {
            Value::Table(t) => collect(&t, x, y, depth + 1, visits, out)?,
            Value::Boolean(false) => {
                *visits += 1;
            },
            other => {
                return Err(mlua::Error::runtime(format!(
                    "a shape cannot be a {}",
                    other.type_name()
                )));
            },
        }
    }
    Ok(())
}

impl Look {
    pub fn load(folder: &Path) -> Result<Self, Error> {
        let libs = StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::UTF8 | StdLib::BIT;
        let lua = Lua::new_with(libs, LuaOptions::default())?;
        lua.set_memory_limit(MEMORY)?;
        let deadline = Rc::new(Cell::new(None));
        let limit = Rc::clone(&deadline);
        lua.set_interrupt(move |_| match limit.get() {
            Some(end) if Instant::now() > end => {
                Err(mlua::Error::runtime("the look took too long to draw"))
            },
            _ => Ok(VmState::Continue),
        });
        let _guard = Budget::arm(&deadline);
        let root = folder.to_path_buf();
        let parts = lua.create_table()?;
        let load = lua.create_function(move |lua, name: String| {
            if let Some(part) = parts.get::<Option<Value>>(name.as_str())? {
                return Ok(part);
            }
            let file = format!("{name}.luau");
            let text = source(&root, &file).map_err(mlua::Error::external)?;
            let part: Value = lua.load(text).set_name(format!("={file}")).eval()?;
            parts.set(name, part.clone())?;
            Ok(part)
        })?;
        lua.globals().set("use", load)?;
        lua.sandbox(true)?;
        let text = source(folder, "look.luau")?;
        let module: Table = lua.load(text).set_name("=look.luau").eval()?;
        let inset = |t: &Table, key: &str| -> mlua::Result<i32> {
            Ok(t.get::<Option<i32>>(key)?.unwrap_or(0).clamp(0, 256))
        };
        let edges: Table = module.get("frame")?;
        let frame = Frame {
            left: inset(&edges, "left")?,
            top: inset(&edges, "top")?,
            right: inset(&edges, "right")?,
            bottom: inset(&edges, "bottom")?,
            shadow: inset(&edges, "shadow")?,
        };
        let name: String = module.get("name")?;
        let bar = inset(&module, "bar")?;
        let stack = module.get::<Option<bool>>("stack")?.unwrap_or(false);
        for part in ["window", "screen", "panel", "cursor"] {
            match module.get::<Value>(part)? {
                Value::Function(_) => {},
                _ => return Err(Error(format!("look.luau needs a {part} function"))),
            }
        }
        drop(_guard);
        Ok(Self {
            name,
            frame,
            bar,
            stack,
            folder: folder.to_path_buf(),
            module,
            deadline,
            lua,
        })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Keep the deadline armed until the returned table has been fully read,
    /// because `__index` or `__len` metamethods can run look code during reads.
    fn run<T>(
        &self,
        name: &str,
        arg: Table,
        read: impl FnOnce(&Table) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let _guard = Budget::arm(&self.deadline);
        let result = self
            .module
            .get::<Function>(name)
            .and_then(|f| f.call::<Table>(arg))
            .map_err(|err| Error(format!("{name}: {err}")))?;
        read(&result)
    }

    fn drawing(name: &str, shapes: &Table) -> Result<Drawing, Error> {
        let mut out = Drawing::default();
        let mut visits = 0;
        collect(shapes, 0.0, 0.0, 0, &mut visits, &mut out)
            .map_err(|err| Error(format!("{name}: {err}")))?;
        Ok(out)
    }

    fn apps(&self, apps: &[App]) -> mlua::Result<Table> {
        let list = self.lua.create_table()?;
        for app in apps {
            let t = self.lua.create_table()?;
            t.set("id", app.id.as_str())?;
            t.set("title", app.title.as_str())?;
            t.set("icon", app.icon.as_str())?;
            t.set("running", app.running)?;
            t.set("focused", app.focused)?;
            list.push(t)?;
        }
        Ok(list)
    }

    /// Origin is the frame's outer corner. The shadow has negative positions.
    pub fn window(&self, info: &WindowInfo) -> Result<Drawing, Error> {
        let t = self.lua.create_table()?;
        t.set("width", info.width)?;
        t.set("height", info.height)?;
        t.set("focused", info.focused)?;
        let tabs = self.lua.create_table()?;
        for tab in &info.tabs {
            let item = self.lua.create_table()?;
            item.set("title", tab.title.as_str())?;
            item.set("app", tab.app.as_str())?;
            item.set("active", tab.active)?;
            tabs.push(item)?;
        }
        t.set("tabs", tabs)?;
        self.run("window", t, |shapes| Self::drawing("window", shapes))
    }

    pub fn screen(&self, info: &ScreenInfo) -> Result<Drawing, Error> {
        let t = self.lua.create_table()?;
        t.set("width", info.width)?;
        t.set("height", info.height)?;
        t.set("name", info.name.as_str())?;
        t.set("index", info.index)?;
        t.set("front", info.front)?;
        t.set("apps", self.apps(&info.apps)?)?;
        self.run("screen", t, |shapes| Self::drawing("screen", shapes))
    }

    /// The pointer's arrow and its size. Its tip is the top left corner.
    pub fn cursor(&self) -> Result<(i32, i32, Drawing), Error> {
        let arg = self.lua.create_table()?;
        self.run("cursor", arg, |result| Self::sized("cursor", result, 128))
    }

    fn sized(name: &str, result: &Table, most: i32) -> Result<(i32, i32, Drawing), Error> {
        let size = |key: &str| -> mlua::Result<i32> {
            Ok(result.get::<Option<i32>>(key)?.unwrap_or(0).clamp(0, most))
        };
        let (width, height) = (
            size("width").map_err(|err| Error(format!("{name}: {err}")))?,
            size("height").map_err(|err| Error(format!("{name}: {err}")))?,
        );
        Ok((width, height, Self::drawing(name, result)?))
    }

    /// The panel sizes itself, or returns an empty list to draw none.
    pub fn panel(&self, info: &PanelInfo) -> Result<(i32, i32, Drawing), Error> {
        let t = self.lua.create_table()?;
        t.set("time", info.time.as_str())?;
        t.set("screens", info.screens.clone())?;
        t.set("front", info.front.as_str())?;
        t.set("apps", self.apps(&info.apps)?)?;
        self.run("panel", t, |result| Self::sized("panel", result, 4_096))
    }
}
