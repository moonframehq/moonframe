//! `app:window`: opens a mod in a window of its own, or raises it, as a
//! control's `window = "<mod>"` does, and closes it again. Any mod may ask
//! for any mod's window, as any control may: the window shows that mod's
//! own view, and what `send` carries reaches its `update` as any message
//! between mods would, so nothing new crosses. The shell is the main
//! window, never a mod's.

use {
    super::APP,
    crate::{
        Data, Display, Error, SHELL, ScreenCorner, WindowPlace,
        node::Instance,
        window::{MOD_WINDOW_HEIGHT, MOD_WINDOW_WIDTH},
    },
    std::path::{Path, PathBuf},
};

mod pane;

pub use pane::PaneWindow;

/// What `app:window` asks.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowRequest {
    /// Opens the mod `name`'s window, or raises it. `send`, delivered to
    /// its `update` before the window draws, lets it open on a page.
    /// `place`, when given, outranks what the mod's `window` key says.
    Open {
        name: String,
        send: Option<Data>,
        place: Option<WindowPlace>,
        /// `{ width, height }`: the size it opens at, over its `window`
        /// key's; an open window grows to it, never shrinks.
        size: Option<(f32, f32)>,
        /// What the asking mod hears when the window closes, however it
        /// closes (its close button or `close`).
        closed: Option<Data>,
    },
    /// Opens the mod in a folder outside the app's in a window of its own,
    /// with scratch state: `{ open = "/abs/folder", state = "scratch" }`.
    Scratch(ScratchWindow),
    /// Opens a mounted copy of a mod in a window of its own, or raises it.
    Pane(PaneWindow),
    /// Closes the mod `name`'s window, if it is open.
    Close(String),
    /// Closes the window of a mounted copy, if it is open.
    ClosePane(Instance),
}

/// A mod from a folder of its own, read and never written, in a window
/// whose state is thrown away as it closes: its own state, what it
/// mounts, its provider's and the topics it publishes are never kept.
#[derive(Clone, Debug, PartialEq)]
pub struct ScratchWindow {
    /// An absolute path to a folder holding `main.luau`.
    pub folder: PathBuf,
    /// The window's title, marking it apart; else the mod's own.
    pub title: Option<String>,
    pub send: Option<Data>,
    pub place: Option<WindowPlace>,
    pub size: Option<(f32, f32)>,
    /// What the asking mod hears when the window closes.
    pub closed: Option<Data>,
}

/// What opens Settings on the list of connections, which the host draws: no
/// mod's name has a slash.
pub const SETTINGS_CONNECTIONS: &str = "settings/connections";

/// Longest title a scratch window takes, in bytes.
const MAX_TITLE: usize = 200;

/// `name`, when it is a mod a window can show: not the shell, which is the
/// main window.
pub(super) fn mod_window(name: &str) -> Result<String, String> {
    if name == SHELL {
        Err("the shell is the main window, not a mod's".to_owned())
    } else if crate::entries::module_name(name) {
        Ok(name.to_owned())
    } else {
        Err(format!("`{name}` is not a mod's name (a-z, 0-9, - and _)"))
    }
}

/// `"<mod>"`, `{ open = "<mod>", send = <msg>, display = "external",
/// fullscreen = true }` or `{ close = "<mod>" }`.
pub(super) fn window(msg: &Data) -> Result<WindowRequest, Error> {
    let fail = |problem: &str| Error::new(format!("`{APP}window`: {problem}"));
    let usage = "takes \"<mod>\", { open = \"<mod>\", send = <msg> } or { close = \"<mod>\" }";
    let name = |value: &Data| match value {
        Data::String(name) => mod_window(name).map_err(|problem| fail(&problem)),
        _ => Err(fail(usage)),
    };
    let fields = match msg {
        Data::String(_) => {
            return Ok(WindowRequest::Open {
                name: name(msg)?,
                send: None,
                place: None,
                size: None,
                closed: None,
            });
        },
        Data::Map(fields) => fields,
        _ => return Err(fail(usage)),
    };
    if fields.contains_key("id") {
        return pane::read(fields);
    }
    if let Some(key) = fields.keys().find(|key| {
        !matches!(
            key.as_str(),
            "open"
                | "send"
                | "close"
                | "desktop"
                | "display"
                | "fullscreen"
                | "on_top"
                | "panel"
                | "private"
                | "size"
                | "state"
                | "title"
                | "closed"
        )
    }) {
        return Err(fail(&format!(
            "unknown key `{key}`; it takes open, send, display, fullscreen, panel, desktop, on_top, private, size, state, title, closed and close, or an id with open or close"
        )));
    }
    let size = match fields.get("size") {
        None | Some(Data::Nil) => None,
        Some(size) => Some(window_size(size).ok_or_else(|| fail(&size_usage()))?),
    };
    let display = match fields.get("display") {
        None | Some(Data::Nil) => None,
        Some(display) => Some(Display::from_data(display).ok_or_else(|| {
            fail("`display` is \"primary\", \"external\" or an id from `app.displays`")
        })?),
    };
    let fullscreen = match fields.get("fullscreen") {
        None | Some(Data::Nil) => None,
        Some(Data::Bool(fullscreen)) => Some(*fullscreen),
        Some(_) => return Err(fail("`fullscreen` is true or false")),
    };
    let panel = match fields.get("panel") {
        None | Some(Data::Nil) => false,
        Some(Data::Bool(panel)) => *panel,
        Some(_) => return Err(fail("`panel` is true or false")),
    };
    let flag = |key: &str| match fields.get(key) {
        None | Some(Data::Nil) => Ok(false),
        Some(Data::Bool(on)) => Ok(*on),
        Some(_) => Err(fail(&format!("`{key}` is true or false"))),
    };
    let (on_top, private) = (flag("on_top")?, flag("private")?);
    if panel && (display.is_some() || fullscreen == Some(true)) {
        return Err(fail(
            "a panel opens at the pointer, on its screen: not with `display` or `fullscreen`",
        ));
    }
    let desktop = desktop(fields.get("desktop")).ok_or_else(|| {
        fail("`desktop` is true, false or the corner it opens at, such as \"top-right\"")
    })?;
    if desktop.is_some() && (panel || on_top || fullscreen == Some(true)) {
        return Err(fail(
            "a window on the desktop is under every other: not with `panel`, `on_top` or `fullscreen`",
        ));
    }
    let place = (display.is_some()
        || fullscreen.is_some()
        || panel
        || desktop.is_some()
        || on_top
        || private)
        .then_some(WindowPlace {
            display,
            fullscreen: fullscreen.unwrap_or(false),
            corner: desktop,
            panel,
            desktop: desktop.is_some(),
            on_top,
            private,
        });
    let send = fields
        .get("send")
        .cloned()
        .filter(|send| *send != Data::Nil);
    let closed = fields
        .get("closed")
        .cloned()
        .filter(|msg| *msg != Data::Nil);
    // A folder, with scratch state.
    if let Some(Data::String(folder)) = fields.get("open")
        && Path::new(folder).is_absolute()
    {
        if fields.contains_key("close") {
            return Err(fail("takes `open` or `close`, not both"));
        }
        if fields.get("state") != Some(&Data::from("scratch")) {
            return Err(fail(
                "a folder opens with `state = \"scratch\"`: its state is thrown away as the window closes",
            ));
        }
        let title = match fields.get("title") {
            None | Some(Data::Nil) => None,
            Some(Data::String(title)) if !title.is_empty() && title.len() <= MAX_TITLE => {
                Some(title.clone())
            },
            Some(_) => return Err(fail(&format!("`title` is text of 1 to {MAX_TITLE} bytes"))),
        };
        return Ok(WindowRequest::Scratch(ScratchWindow {
            folder: PathBuf::from(folder),
            title,
            send,
            place,
            size,
            closed,
        }));
    }
    if let Some(key) = ["state", "title"]
        .into_iter()
        .find(|key| fields.contains_key(*key))
    {
        return Err(fail(&format!(
            "`{key}` goes with a folder: {{ open = \"/path/to/mod\", state = \"scratch\" }}"
        )));
    }
    if closed.is_some() && !fields.contains_key("open") {
        return Err(fail("`closed` goes with `open`"));
    }
    if fields.len() == 1
        && let Some(Data::String(open)) = fields.get("open")
        && open.as_ref() as &str == SETTINGS_CONNECTIONS
    {
        return Ok(WindowRequest::Open {
            name: SETTINGS_CONNECTIONS.to_owned(),
            send: None,
            place: None,
            size: None,
            closed: None,
        });
    }
    match (fields.get("open"), fields.get("close")) {
        (Some(open), None) => Ok(WindowRequest::Open {
            name: name(open)?,
            send,
            place,
            size,
            closed,
        }),
        (None, Some(close))
            if !fields.contains_key("send") && place.is_none() && size.is_none() =>
        {
            Ok(WindowRequest::Close(name(close)?))
        },
        (None, Some(_)) if place.is_some() || size.is_some() => Err(fail(
            "`display`, `fullscreen`, `panel` and `size` go with `open`",
        )),
        (None, Some(_)) => Err(fail("`send` goes with `open`")),
        (Some(_), Some(_)) => Err(fail("takes `open` or `close`, not both")),
        (None, None) => Err(fail(usage)),
    }
}

/// What `size` takes, for one that is something else.
pub(super) fn size_usage() -> String {
    format!(
        "`size` is {{ width, height }}, width {}–{} and height {}–{}",
        MOD_WINDOW_WIDTH.start(),
        MOD_WINDOW_WIDTH.end(),
        MOD_WINDOW_HEIGHT.start(),
        MOD_WINDOW_HEIGHT.end()
    )
}

/// `{ width, height }` within what a mod's window may ask for.
pub(super) fn window_size(value: &Data) -> Option<(f32, f32)> {
    let Data::Map(fields) = value else {
        return None;
    };
    if fields.keys().any(|key| key != "width" && key != "height") {
        return None;
    }
    let number = |key: &str| match fields.get(key)? {
        Data::Integer(value) => Some(*value as f32),
        Data::Number(value) => Some(*value as f32),
        _ => None,
    };
    let (width, height) = (number("width")?, number("height")?);
    (MOD_WINDOW_WIDTH.contains(&width) && MOD_WINDOW_HEIGHT.contains(&height))
        .then_some((width, height))
}

/// Where a window on the desktop opens: `Some(None)` when it is not one,
/// `None` for what `desktop` does not take. At the bottom right when it does
/// not say: the Finder's icons start at the top right.
fn desktop(asked: Option<&Data>) -> Option<Option<ScreenCorner>> {
    match asked {
        None | Some(Data::Nil | Data::Bool(false)) => Some(None),
        Some(Data::Bool(true)) => Some(Some(ScreenCorner::BottomRight)),
        Some(Data::String(corner)) => ScreenCorner::parse(corner).map(Some),
        Some(_) => None,
    }
}

// keep-sorted start
#[cfg(test)]
mod desktop_tests;
#[cfg(test)]
mod on_top_tests;
#[cfg(test)]
mod panel_tests;
#[cfg(test)]
mod scratch_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end
