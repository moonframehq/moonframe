//! A module's view drawn once more for another screen, as plain JSON.
//!
//! The window's own drawing is left as it is: this draw reads `app` through
//! a lens of its own, and keeps no list, tree or read. The tree is the one
//! `conformance/README.md` defines, with what a phone may not have taken out:
//!
//! - a message is `{ "act": "<id>" }`, and what it sends stays here;
//! - a list holds the rows asked for, under `children`, and `start`;
//! - an instance or a mounted mod is `{ type = "instance", key }`, for the
//!   workspace to fill in;
//! - a secret field's value stays here: `kept` says that it has one;
//! - what reaches the computer (a terminal, a page, a file) is a note.

use {
    super::{AppData, Data, Error, Lens, ListWindow, Module},
    crate::{Instance, Node, Stylesheet, component::Library, node, received::Origin},
    mlua::{Function, Lua, Table, Value},
    serde_json::{Map, Value as Json, json},
    sha2::{Digest as _, Sha256},
    std::{collections::BTreeMap, fmt::Write as _, rc::Rc},
};

/// The most elements and values, and bytes of text, one screen carries.
pub(crate) const MAX_VALUES: usize = 60_000;
pub(crate) const MAX_TEXT: usize = 1024 * 1024;
/// Deepest tables are followed: a table that holds itself ends here.
const MAX_DEPTH: usize = 64;
/// Rows a list builds before the screen says which it shows, and at most.
const FIRST_ROWS: usize = 40;
const MAX_ROWS: usize = 200;

/// Props that hold a message a tap sends as it is.
const TAPS: &[&str] = &["dismiss", "msg", "outside"];
/// Props that hold a message sent with what was typed or chosen.
const VALUES: &[&str] = &["change", "select", "submit"];
/// Props only the computer's window acts on: pointers, keys and measures.
/// `locate` would answer with where the computer is, not the phone.
const LEFT_OUT: &[&str] = &[
    "__line",
    "browser",
    "capture",
    "carry",
    "drag",
    "drop",
    "locate",
    "measure",
    "move",
    "paste",
    "reach_end",
    "resize",
    "routed",
    "scrolled",
];
/// Elements that reach the computer itself, never drawn elsewhere.
const WITHHELD: &[&str] = &["browser", "document", "luau", "terminal", "video", "view"];

/// What one control on the screen sends.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Act {
    pub(crate) to: Option<String>,
    pub(crate) msg: Data,
    /// Whether it is sent with a value: a field's text, an option.
    pub(crate) valued: bool,
}

/// What a draw of one module gave.
pub(crate) struct Drawn {
    pub(crate) tree: Json,
    pub(crate) acts: BTreeMap<String, Act>,
    /// What it mounts, to be drawn under the key its place in `tree` has.
    pub(crate) mounts: Vec<Mounts>,
    /// How many values it has, and bytes of text.
    pub(crate) values: usize,
    pub(crate) text: usize,
}

pub(crate) enum Mounts {
    Instance(Instance),
    Mod(String),
}

impl Module {
    /// Draws the view for a screen that shows `app`, with `props` if it is
    /// an instance drawn with others there.
    pub(crate) fn remote_view(
        &mut self,
        owner: &str,
        app: &Rc<AppData>,
        props: Option<&Data>,
        rows: &BTreeMap<String, ListWindow>,
        sheet: &Stylesheet,
    ) -> Result<Drawn, Error> {
        // A view can change its state, though it should not.
        self.needs_save = true;
        self.meter.reset();
        let lens = Lens::new(&self.lua, None, self.origin)?;
        let app = lens.open(&self.lua, app)?;
        let props = match props {
            Some(props) => props.to_lua(&self.lua)?,
            None => self.props.clone(),
        };
        let view = &self.definition.view;
        let tree = if self.definition.component {
            view.call::<Value>((props, self.state.clone(), app))
        } else {
            view.call::<Value>((self.state.clone(), app, props))
        }
        .map_err(|error| Error::from(error).context("view"))?;
        let mut writer = Writer {
            lua: &self.lua,
            owner,
            rows,
            sheet,
            origin: self.origin,
            values: 0,
            text: 0,
            acts: BTreeMap::new(),
            mounts: Vec::new(),
        };
        let tree = writer
            .checked(&tree)
            .and_then(|()| writer.value(&tree, 0))
            .map_err(|error| error.context("view"))?;
        Ok(Drawn {
            values: writer.values,
            text: writer.text,
            tree,
            acts: writer.acts,
            mounts: writer.mounts,
        })
    }

    /// The `styles` it draws with, by selector: those of the components it
    /// used, in name order, then its own.
    pub(crate) fn remote_styles(
        &self,
        library: &Library,
        rules: &mut Map<String, Json>,
    ) -> Result<(), Error> {
        let mut sets = Vec::new();
        for name in self.loaded_components()? {
            sets.push(library.definition(&self.lua, &name)?.get("styles")?);
        }
        sets.extend(self.definition.styles.clone());
        for set in sets {
            if let Json::Object(set) = plain(&Data::read(&set)?) {
                rules.extend(set);
            }
        }
        Ok(())
    }
}

struct Writer<'a> {
    lua: &'a Lua,
    owner: &'a str,
    rows: &'a BTreeMap<String, ListWindow>,
    sheet: &'a Stylesheet,
    origin: Origin,
    values: usize,
    text: usize,
    acts: BTreeMap<String, Act>,
    mounts: Vec<Mounts>,
}

impl Writer<'_> {
    /// A window someone sent is refused here for what it is in the window.
    /// Its rows' functions can change it afterwards, so what is written is
    /// held to the same as it is written (`held`, `table`).
    fn checked(&self, value: &Value) -> Result<(), Error> {
        if self.origin == Origin::Received {
            node::read(value, self.sheet, self.rows, false, self.origin)?;
        }
        Ok(())
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<Json, Error> {
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(Error::new("too much to draw on another screen"));
        }
        if depth > MAX_DEPTH {
            return Err(Error::new("nested too deep for another screen"));
        }
        Ok(match value {
            Value::Boolean(value) => Json::Bool(*value),
            Value::Integer(value) => Json::from(*value),
            Value::Number(value) => number(*value),
            Value::String(value) => {
                let text = value.to_string_lossy();
                self.text += text.len();
                if self.text > MAX_TEXT {
                    return Err(Error::new("too much text for another screen"));
                }
                Json::String(text)
            },
            Value::Table(table) => self.table(table, depth)?,
            // A large table of `app` or `props`, which may hold elements and
            // messages as any other.
            Value::UserData(_) => match tables(self.lua, &Data::read(value)?)? {
                Value::Table(table) => self.table(&table, depth)?,
                _ => Json::Null,
            },
            _ => Json::Null,
        })
    }

    fn table(&mut self, table: &Table, depth: usize) -> Result<Json, Error> {
        let mut fields = BTreeMap::new();
        for pair in table.pairs::<Value, Value>() {
            if let (Value::String(key), value) = pair? {
                fields.insert(key.to_string_lossy(), value);
            }
        }
        let len = table.raw_len();
        if fields.is_empty() {
            return (1..=len)
                .map(|index| self.value(&table.raw_get(index)?, depth + 1))
                .collect::<Result<_, Error>>()
                .map(Json::Array);
        }
        let kind = match fields.get("type") {
            Some(Value::String(kind)) => kind.to_string_lossy(),
            _ => String::new(),
        };
        if let Some(held) = self.held(&kind, table, &fields)? {
            return Ok(held);
        }
        let to = match fields.get("to") {
            Some(Value::String(to)) => Some(to.to_string_lossy()),
            _ => None,
        };
        let secret = kind == "secure"
            || matches!(fields.get("secret"), Some(value) if !matches!(value, Value::Nil | Value::Boolean(false)));
        let mut object = Map::new();
        for (key, value) in &fields {
            let name = key.as_str();
            if secret && name == "value" {
                if matches!(value, Value::String(text) if !text.as_bytes().is_empty()) {
                    object.insert("kept".to_owned(), Json::Bool(true));
                }
                continue;
            }
            let valued = VALUES.contains(&name);
            if valued || TAPS.contains(&name) {
                if !matches!(value, Value::Nil | Value::Boolean(false)) {
                    object.insert(key.clone(), self.act(to.as_deref(), value, valued)?);
                }
            } else if name == "images" && self.origin == Origin::Received {
                // Its pictures are files and addresses.
            } else if kind == "map" && matches!(name, "key" | "provider") {
                // The owner's key to a map service stays here: the phone has
                // a map of its own.
            } else if name != "to" && !LEFT_OUT.contains(&name) && !value.is_function() {
                object.insert(key.clone(), self.value(value, depth + 1)?);
            }
        }
        let children = match (kind.as_str(), fields.get("row")) {
            ("list", Some(Value::Function(row))) => {
                let count = fields.get("count").and_then(whole).unwrap_or(0);
                self.rows(row, count, &mut object, depth)?
            },
            _ => {
                let mut children = Vec::with_capacity(len);
                for index in 1..=len {
                    match table.raw_get::<Value>(index)? {
                        Value::Boolean(false) | Value::Nil => {},
                        child => children.push(self.value(&child, depth + 1)?),
                    }
                }
                children
            },
        };
        if !children.is_empty() {
            object.insert("children".to_owned(), Json::Array(children));
        }
        Ok(Json::Object(object))
    }

    /// What stands for an element that is drawn elsewhere or not at all.
    fn held(
        &mut self,
        kind: &str,
        table: &Table,
        fields: &BTreeMap<String, Value>,
    ) -> Result<Option<Json>, Error> {
        let mounted = match kind {
            // Read as the window reads it, so what may be mounted here, and
            // by whom, is decided in one place.
            "instance" | "mount" => {
                let value = Value::Table(table.clone());
                match node::read(&value, self.sheet, self.rows, false, self.origin)?.0 {
                    Node::Instance(instance) => Mounts::Instance(instance),
                    Node::Mount(name) => Mounts::Mod(name),
                    _ => return Ok(Some(withheld(kind))),
                }
            },
            "image" if self.origin == Origin::Received || !reachable(fields.get("src")) => {
                return Ok(Some(withheld(kind)));
            },
            // Decided on the type as it is written, which nothing it runs can
            // change any more.
            _ if self.origin == Origin::Received
                && !kind.is_empty()
                && !node::received_may_draw(kind) =>
            {
                return Ok(Some(withheld(kind)));
            },
            _ if WITHHELD.contains(&kind) => return Ok(Some(withheld(kind))),
            _ => return Ok(None),
        };
        let key = match &mounted {
            Mounts::Instance(instance) => instance.key(self.owner),
            Mounts::Mod(name) => name.clone(),
        };
        self.mounts.push(mounted);
        Ok(Some(json!({ "type": "instance", "key": key })))
    }

    fn rows(
        &mut self,
        row: &Function,
        count: usize,
        list: &mut Map<String, Json>,
        depth: usize,
    ) -> Result<Vec<Json>, Error> {
        let id = list.get("id").and_then(Json::as_str).unwrap_or_default();
        let (start, len) = self
            .rows
            .get(id)
            .map_or((0, FIRST_ROWS), |window| (window.start, window.len));
        let start = start.min(count);
        let end = start.saturating_add(len.min(MAX_ROWS)).min(count);
        list.insert("start".to_owned(), Json::from(start));
        (start..end)
            .map(|index| {
                let built = row
                    .call::<Value>(index + 1)
                    .map_err(|error| Error::from(error).context("row"))?;
                self.checked(&built)?;
                self.value(&built, depth + 1)
            })
            .collect()
    }

    /// Keeps what a control sends, and names it by what that is: the same
    /// message has the same name in the next draw, so a tap on a view that
    /// changed elsewhere still counts.
    fn act(&mut self, to: Option<&str>, msg: &Value, valued: bool) -> Result<Json, Error> {
        let msg = Data::read(msg)?;
        let mut hash = Sha256::new();
        for part in [
            self.owner,
            to.unwrap_or_default(),
            if valued {
                "v"
            } else {
                ""
            },
        ] {
            hash.update(part.len().to_le_bytes());
            hash.update(part);
        }
        hash.update(plain(&msg).to_string());
        let mut id = String::with_capacity(32);
        for byte in hash.finalize().iter().take(16) {
            let _ = write!(id, "{byte:02x}");
        }
        self.acts.insert(id.clone(), Act {
            to: to.map(str::to_owned),
            msg,
            valued,
        });
        Ok(json!({ "act": id }))
    }
}

/// `data` as tables all the way down, with no proxy among them.
fn tables(lua: &Lua, data: &Data) -> Result<Value, Error> {
    Ok(match data {
        Data::Map(fields) => {
            let table = lua.create_table()?;
            for (key, value) in fields {
                table.raw_set(key.as_str(), tables(lua, value)?)?;
            }
            Value::Table(table)
        },
        Data::List(values) => {
            let table = lua.create_table()?;
            for value in values.iter() {
                table.raw_push(tables(lua, value)?)?;
            }
            Value::Table(table)
        },
        Data::VirtualList(list) => {
            let table = lua.create_table()?;
            for index in 0..list.len() {
                table.raw_push(tables(lua, &list.get(index).unwrap_or(Data::Nil))?)?;
            }
            Value::Table(table)
        },
        other => other.to_lua(lua)?,
    })
}

/// Whether a picture is one the other screen can have: from the web, or in
/// the view itself. A path names a file of this computer.
fn reachable(src: Option<&Value>) -> bool {
    matches!(src, Some(Value::String(src)) if {
        let src = src.to_string_lossy();
        src.starts_with("https://") || src.starts_with("data:image/")
    })
}

fn withheld(kind: &str) -> Json {
    json!({ "type": "unavailable", "title": "Open on your computer", "icon": "monitor", "of": kind })
}

fn whole(value: &Value) -> Option<usize> {
    match value {
        Value::Integer(value) => usize::try_from(*value).ok(),
        Value::Number(value) if value.fract() == 0. && *value >= 0. => Some(*value as usize),
        _ => None,
    }
}

/// A whole number without a fraction, as both hosts compare them.
fn number(value: f64) -> Json {
    if value.fract() == 0. && value.abs() < 2f64.powi(53) {
        Json::from(value as i64)
    } else {
        serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number)
    }
}

/// `data` as JSON, its keys in order.
pub(crate) fn plain(data: &Data) -> Json {
    match data {
        Data::Nil => Json::Null,
        Data::Bool(value) => Json::Bool(*value),
        Data::Integer(value) => Json::from(*value),
        Data::Number(value) => number(*value),
        Data::String(value) => Json::from(value.as_str()),
        Data::List(values) => values.iter().map(plain).collect(),
        Data::Map(fields) => Json::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), plain(value)))
                .collect(),
        ),
        Data::VirtualList(list) => (0..list.len())
            .map(|index| plain(&list.get(index).unwrap_or(Data::Nil)))
            .collect(),
    }
}
