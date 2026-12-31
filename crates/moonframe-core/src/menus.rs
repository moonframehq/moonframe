//! What the shell asks of the menu bar and the About panel, in
//! `main.luau`:
//!
//! ```lua
//! return mod {
//!     about = { version = "1.2", description = "...", website = "https://...", copyright = "..." },
//!     menus = {
//!         { title = "File", items = {
//!             { label = "New Shell", msg = "new", to = "agent", shortcut = "secondary-t" },
//!             { label = "Compact", msg = { density = "compact" }, checked = { density = "compact" } },
//!             "-",
//!             { label = "Close Window", command = "close-window", shortcut = "secondary-w" },
//!         } },
//!     },
//!     ...
//! }
//! ```
//!
//! The host draws them after its own app menu (About, Quit) and before its
//! View and Developer menus, into which a menu of the same title merges.
//! A menu titled `app` joins its items to the app menu, after About.

use crate::{
    Action, Error,
    keys::Chord,
    read::{Cx, Fields, Read},
};

/// The most menus, and items in one, a shell may ask for.
const MOST_MENUS: usize = 12;
const MOST_ITEMS: usize = 64;

/// One menu in the bar.
#[derive(Clone, Debug, PartialEq)]
pub struct AppMenu {
    pub title: String,
    pub items: Vec<MenuEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// `"-"`: a line between groups.
    Separator,
    Item(MenuCommand),
}

impl MenuEntry {
    /// Whether the menu bar has a row for it.
    pub fn listed(&self) -> bool {
        !matches!(self, Self::Item(item) if item.hidden || !item.available)
    }
}

/// A menu item: what it says, what it does, and its key.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuCommand {
    pub label: String,
    /// A message for a mod (the shell, without `to`), or an app command.
    pub action: Action,
    /// A key such as `secondary-t`, checked as `keys` are; or a single key
    /// that types text (`j`), which works only while no text field or
    /// terminal has focus.
    pub shortcut: Option<Chord>,
    /// Whether it shows a check mark now.
    pub checked: bool,
    /// Whether it runs once per press of its shortcut (`once = true`): a
    /// held shortcut's repeats run nothing.
    pub once: bool,
    /// Left out of the menu bar (`hidden = true`): only its shortcut runs
    /// it, in a text field too, where a mod's `keys` do not reach.
    pub hidden: bool,
    /// What must be there for it to be listed and active, if anything.
    pub needs: Option<MenuNeed>,
    /// Whether what it `needs` is there now.
    pub available: bool,
    /// `checked = { layout = "library" }`: checked while the shell's state
    /// has each of these values, so a choice the shell keeps shows as
    /// ticked. None for an item checked always or never.
    pub check: Option<Vec<(String, crate::Data)>>,
}

/// What a menu item is only for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuNeed {
    /// `mod = "<name>"`: that mod is loaded.
    Mod(String),
    /// `region = "<name>"`: any mod draws there.
    Region(String),
}

impl MenuCommand {
    /// Names it among the menus, so a key bound to it finds it after a
    /// reload: its menu's title and its label.
    pub fn id(&self, menu: &str) -> String {
        format!("{menu}\u{1f}{}", self.label)
    }
}

/// What the About panel says besides the app's name and icon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub website: Option<String>,
    pub copyright: Option<String>,
}

impl Read for About {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&[
            "name",
            "version",
            "description",
            "website",
            "copyright",
        ]])?;
        Ok(Self {
            name: fields.get("name")?,
            version: fields.get("version")?,
            description: fields.get("description")?,
            website: fields.get("website")?,
            copyright: fields.get("copyright")?,
        })
    }
}

/// `menus = { ... }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menus(pub Vec<AppMenu>);

impl Read for Menus {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        let mut menus = Vec::new();
        let visited = crate::read::visit_sequence(value, |index, menu| {
            let cx = cx.index(index);
            if index > MOST_MENUS {
                return Err(cx.fail(format!("at most {MOST_MENUS} menus")));
            }
            let fields = Fields::read(&menu, &cx, &[&["title", "items"]])?;
            let title: String = fields.need("title")?;
            let Some(items) = fields.raw("items") else {
                return Err(cx.key("items").fail("items is a list of items and \"-\""));
            };
            let mut entries = Vec::new();
            let items_visited = crate::read::visit_sequence(items, |at, item| {
                let cx = cx.key("items").index(at);
                if at > MOST_ITEMS {
                    return Err(cx.fail(format!("at most {MOST_ITEMS} items in a menu")));
                }
                entries.push(entry(&item, &cx)?);
                Ok(())
            })?;
            if !items_visited {
                return Err(cx.key("items").fail("items is a list of items and \"-\""));
            }
            menus.push(AppMenu {
                title,
                items: entries,
            });
            Ok(())
        })?;
        if !visited {
            return Err(cx.fail("menus is a list of { title, items }"));
        }
        Ok(Self(menus))
    }
}

/// `"-"`, or `{ label, msg, to, command, shortcut, checked, once, hidden }`.
fn entry(item: &mlua::Value, cx: &Cx) -> Result<MenuEntry, Error> {
    if let mlua::Value::String(text) = item {
        return match &*text.to_str().map_err(|error| cx.fail(error.to_string()))? {
            "-" => Ok(MenuEntry::Separator),
            _ => Err(cx.fail("a menu item is \"-\" or { label, msg or command }")),
        };
    }
    let fields = Fields::read(item, cx, &[&[
        "label", "msg", "to", "command", "shortcut", "checked", "once", "hidden", "mod", "region",
    ]])?;
    let label: String = fields.need("label")?;
    let action = Action::from_fields(&fields)?
        .ok_or_else(|| cx.fail("a menu item needs `msg` (with `to`) or `command`"))?;
    if matches!(action, Action::Browser { .. }) {
        return Err(cx.key("command").fail("a menu item cannot drive a browser"));
    }
    let shortcut = fields
        .get::<String>("shortcut")?
        .map(|name| Chord::parse_typed(&name).map_err(|problem| cx.key("shortcut").fail(problem)))
        .transpose()?;
    let hidden = fields.get("hidden")?.unwrap_or(false);
    if hidden && shortcut.is_none() {
        return Err(cx
            .key("hidden")
            .fail("a hidden menu item needs a `shortcut`: nothing else runs it"));
    }
    let (checked, check) = match fields.raw("checked") {
        None | Some(mlua::Value::Nil) => (false, None),
        Some(mlua::Value::Boolean(on)) => (*on, None),
        Some(value) if crate::read::is_table_like(value) => {
            let cx = cx.key("checked");
            let crate::Data::Map(values) =
                crate::Data::read(value).map_err(|error| cx.fail(error.to_string()))?
            else {
                return Err(
                    cx.fail("checked is true, false, or { key = value } of the shell's state")
                );
            };
            if values.is_empty() {
                return Err(cx.fail("checked = { key = value } names at least one key"));
            }
            (false, Some(values.into_iter().collect()))
        },
        Some(_) => {
            return Err(cx
                .key("checked")
                .fail("checked is true, false, or { key = value } of the shell's state"));
        },
    };
    let needs = match (fields.get("mod")?, fields.get("region")?) {
        (None, None) => None,
        (Some(name), None) => Some(MenuNeed::Mod(name)),
        (None, Some(name)) => Some(MenuNeed::Region(name)),
        (Some(_), Some(_)) => {
            return Err(cx.fail("a menu item is for a `mod` or a `region`, not both"));
        },
    };
    Ok(MenuEntry::Item(MenuCommand {
        label,
        action,
        shortcut,
        checked,
        check,
        once: fields.get("once")?.unwrap_or(false),
        hidden,
        needs,
        available: true,
    }))
}
