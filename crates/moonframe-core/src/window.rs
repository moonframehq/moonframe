//! The window around the layout: what the shell asks of it (`window = { ... }`
//! in `main.luau`), and what every view sees of it as `app.window`.
//!
//! ```lua
//! return mod {
//!   window = { titlebar = "hidden", traffic_lights = { x = 12, y = 14 } },
//!   view = function(state, app)
//!     return ui.column { grow = true,
//!       ui.row { drag = true, height = 38, ... }, -- the title bar
//!       ...
//!     }
//!   end,
//! }
//! ```

use {
    crate::{
        Data, Error,
        read::{Cx, Fields, Read},
    },
    std::collections::BTreeMap,
};

tokens! {
    /// Who draws the title bar.
    Titlebar {
        /// The system's, with its title and window buttons.
        System = "system",
        /// None: the layout reaches the top edge and draws its own. macOS
        /// keeps its traffic lights over it; Linux and Windows draw no
        /// window buttons, so the layout does (`minimize`, `maximize` and
        /// `close-window` commands).
        Hidden = "hidden",
    }
}

#[allow(
    clippy::derivable_impls,
    reason = "`tokens!` writes the derives, without Default"
)]
impl Default for Titlebar {
    fn default() -> Self {
        Self::System
    }
}

tokens! {
    /// What a mod's window shows behind its layout, wherever the layout
    /// paints no background.
    Material {
        /// macOS's translucent sidebar backdrop, the desktop showing
        /// through it as through Finder's sidebar.
        Sidebar = "sidebar",
    }
}

tokens! {
    /// The system the app runs on, for views that draw window buttons.
    Platform {
        Macos = "macos",
        Linux = "linux",
        Windows = "windows",
    }
}

impl Platform {
    /// This build's; other Unix desktops count as Linux, as GPUI treats them.
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// What the shell asks of the window. The host opens the window with it,
/// so a change takes effect when the app next starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chrome {
    pub titlebar: Titlebar,
    /// Where macOS puts its traffic lights under a hidden title bar: the
    /// first button's offset from the window's top left, in pixels.
    pub traffic_lights: Option<(f32, f32)>,
    /// The size the window opens at, `(width, height)`, before the user
    /// resizes it; the host's default when unset.
    pub size: Option<(f32, f32)>,
    /// The smallest the user can make it; the host's when unset.
    pub min_size: Option<(f32, f32)>,
    /// Which windows open as large as one was, rather than at `size`.
    pub remember: Remember,
    /// Closing the last window hides it and the app stays open, where a
    /// Dock icon can bring it back: macOS. Elsewhere it quits all the same.
    pub stay_open: bool,
}

/// Which of the app's windows open where and as large as one was
/// (`remember`), rather than at the shell's `size`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Remember {
    /// The first as it last was, another as large as the one in front (`true`).
    #[default]
    Every,
    /// The first as it last was, another at `size` (`"first"`).
    First,
    /// Each at `size`, the first in the middle of the screen (`false`).
    Never,
}

impl Read for Remember {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        match value {
            mlua::Value::Boolean(true) => Ok(Self::Every),
            mlua::Value::Boolean(false) => Ok(Self::Never),
            mlua::Value::String(which) if which.as_bytes() == b"first" => Ok(Self::First),
            _ => Err(cx.fail("is true, false or \"first\"")),
        }
    }
}

impl Chrome {
    /// The size another main window opens at; `None` for that of the one in
    /// front.
    pub fn new_window_size(&self) -> Option<(f32, f32)> {
        self.size.filter(|_| self.remember != Remember::Every)
    }
}

/// The smallest a main window is unless its shell's `min_size` says so.
pub const SMALLEST_WINDOW: (f32, f32) = (640.0, 400.0);

/// The sizes a shell may ask of the window.
const WINDOW_WIDTH: std::ops::RangeInclusive<f32> = 320.0..=4000.0;
const WINDOW_HEIGHT: std::ops::RangeInclusive<f32> = 100.0..=3000.0;

/// How far traffic lights can move from the corner.
const TRAFFIC_LIGHTS: std::ops::RangeInclusive<f32> = 0.0..=200.0;

impl Read for Chrome {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&[
            "titlebar",
            "traffic_lights",
            "size",
            "min_size",
            "remember",
            "stay_open",
        ]])?;
        let pair = |key: &str, or: (f32, f32)| -> Result<Option<(f32, f32)>, Error> {
            let Some(value) = fields.raw(key) else {
                return Ok(None);
            };
            let size = Fields::read(value, &cx.key(key), &[&["width", "height"]])?;
            Ok(Some((
                size.number("width", WINDOW_WIDTH)?.unwrap_or(or.0),
                size.number("height", WINDOW_HEIGHT)?.unwrap_or(or.1),
            )))
        };
        let size = pair("size", (1280.0, 820.0))?;
        let min_size = pair("min_size", SMALLEST_WINDOW)?;
        let least = min_size.unwrap_or(SMALLEST_WINDOW);
        if let Some(size) = size
            && (size.0 < least.0 || size.1 < least.1)
        {
            return Err(cx.key("size").fail(format!(
                "is smaller than the window may be, {} by {}; `min_size` sets that",
                least.0, least.1
            )));
        }
        Ok(Self {
            titlebar: fields.get("titlebar")?.unwrap_or_default(),
            traffic_lights: traffic_lights(&fields, cx)?,
            size,
            min_size,
            remember: fields.get("remember")?.unwrap_or_default(),
            stay_open: fields.get("stay_open")?.unwrap_or_default(),
        })
    }
}

/// Where a `window` table puts the traffic lights.
fn traffic_lights(fields: &Fields, cx: &Cx) -> Result<Option<(f32, f32)>, Error> {
    let Some(value) = fields.raw("traffic_lights") else {
        return Ok(None);
    };
    let cx = cx.key("traffic_lights");
    let point = Fields::read(value, &cx, &[&["x", "y"]])?;
    Ok(Some((
        point.number("x", TRAFFIC_LIGHTS)?.unwrap_or(0.0),
        point.number("y", TRAFFIC_LIGHTS)?.unwrap_or(0.0),
    )))
}

/// The window a mod opens in, of its own (`window = { size = { width,
/// height }, min_size = { width, height }, display = "external",
/// fullscreen = true, titlebar = "hidden", traffic_lights = { x, y } }` on a
/// mod other than the shell): the size it opens at, the smallest the user can
/// make it, where, and whether its layout goes under the title bar, as
/// [`Chrome`] says for the shell. The host keeps it within the screen and
/// falls back to its own size for what is unset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModWindowSize {
    pub size: Option<(f32, f32)>,
    pub min_size: Option<(f32, f32)>,
    pub place: WindowPlace,
    /// Who draws its title bar; when unset the host does, as it likes: the
    /// system's, or a bar like the main window's where that hides its own.
    pub titlebar: Option<Titlebar>,
    /// Where macOS puts its traffic lights under a hidden title bar: the
    /// first button's offset from the window's top left, in pixels.
    pub traffic_lights: Option<(f32, f32)>,
    /// What shows behind its layout (`material = "sidebar"`); the theme's
    /// background when unset.
    pub material: Option<Material>,
}

/// Where a mod's window opens: on which screen, whether it fills it, and
/// at which of its corners (else centered); or as a panel at the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowPlace {
    pub display: Option<Display>,
    pub fullscreen: bool,
    pub corner: Option<ScreenCorner>,
    /// A panel (`app:window` with `panel = true`): just below the pointer,
    /// kept on its screen, over every Space and full-screen app, taking
    /// the keyboard without bringing the app forward, and closed when
    /// another window takes the keyboard.
    pub panel: bool,
    /// Part of the desktop (`desktop = true`, or the corner it opens at):
    /// under every window and over the wallpaper and its icons, on every
    /// Space, with no title bar, shadow or background of its own.
    pub desktop: bool,
    /// Above every other app's windows (`on_top = true`), staying there
    /// while another app is in front.
    pub on_top: bool,
    /// Left out of screen captures, recordings and screen sharing
    /// (`private = true`), where the system allows it.
    pub private: bool,
}

impl WindowPlace {
    /// Whether it asks for what only the app's own mods may: a panel, a
    /// window above every app or on the desktop, or one hidden from
    /// captures.
    pub fn special(&self) -> bool {
        self.panel || self.desktop || self.on_top || self.private
    }
}

/// A corner of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ScreenCorner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|corner| corner.name() == name)
    }

    /// Whether it is at the top of the screen, and at its left.
    pub fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    pub fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }
}

/// A screen a window can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// The screen with the menu bar.
    Primary,
    /// The first screen that is not the primary one; the primary one when
    /// there is no other, so a preview still opens.
    External,
    /// An `id` from `app.displays`.
    Id(i64),
}

impl Display {
    /// Reads `"primary"`, `"external"` or an `id` from `app.displays`.
    pub(crate) fn from_data(value: &Data) -> Option<Self> {
        match value {
            Data::String(name) if name == "primary" => Some(Self::Primary),
            Data::String(name) if name == "external" => Some(Self::External),
            Data::Integer(id) => Some(Self::Id(*id)),
            _ => None,
        }
    }
}

/// The sizes a mod's window may ask for, opening and at its smallest.
pub(crate) const MOD_WINDOW_WIDTH: std::ops::RangeInclusive<f32> = 200.0..=4000.0;
pub(crate) const MOD_WINDOW_HEIGHT: std::ops::RangeInclusive<f32> = 160.0..=3000.0;

impl Read for ModWindowSize {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        let fields = Fields::read(value, cx, &[&[
            "size",
            "min_size",
            "display",
            "fullscreen",
            "titlebar",
            "traffic_lights",
            "material",
        ]])?;
        let pair = |key: &str| -> Result<Option<(f32, f32)>, Error> {
            let Some(value) = fields.raw(key) else {
                return Ok(None);
            };
            let cx = cx.key(key);
            let size = Fields::read(value, &cx, &[&["width", "height"]])?;
            match (
                size.number("width", MOD_WINDOW_WIDTH)?,
                size.number("height", MOD_WINDOW_HEIGHT)?,
            ) {
                (Some(width), Some(height)) => Ok(Some((width, height))),
                _ => Err(cx.fail("takes both `width` and `height`")),
            }
        };
        let (size, min_size) = (pair("size")?, pair("min_size")?);
        if let (Some(size), Some(min)) = (size, min_size)
            && (min.0 > size.0 || min.1 > size.1)
        {
            return Err(cx
                .key("min_size")
                .fail("is larger than `size`, the size the window opens at"));
        }
        let display = match fields.raw("display") {
            None => None,
            Some(mlua::Value::String(name)) => Some(name.to_string_lossy().to_string())
                .and_then(|name| Display::from_data(&Data::String(name))),
            Some(mlua::Value::Integer(id)) => Display::from_data(&Data::Integer(*id)),
            Some(_) => None,
        };
        if fields.raw("display").is_some() && display.is_none() {
            return Err(cx
                .key("display")
                .fail("is \"primary\", \"external\" or an id from `app.displays`"));
        }
        let fullscreen = match fields.raw("fullscreen") {
            None => false,
            Some(mlua::Value::Boolean(fullscreen)) => *fullscreen,
            Some(_) => return Err(cx.key("fullscreen").fail("is true or false")),
        };
        Ok(Self {
            size,
            min_size,
            place: WindowPlace {
                display,
                fullscreen,
                corner: None,
                panel: false,
                desktop: false,
                on_top: false,
                private: false,
            },
            titlebar: fields.get("titlebar")?,
            traffic_lights: traffic_lights(&fields, cx)?,
            material: fields.get("material")?,
        })
    }
}

/// The window as views see it: `app.window`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// Which of the app's main windows it is, as a provider names the one a
    /// message came from; none for another kind, or where the host has one.
    pub id: Option<u64>,
    pub platform: Platform,
    /// The title bar the window has: `hidden` only where the system agreed
    /// to leave it out (a Linux compositor may insist on its own).
    pub titlebar: Titlebar,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Whether it is the frontmost window, which title bars often show.
    pub active: bool,
    /// Closed but kept, off the screen, by an app that stays open
    /// (`stay_open`).
    pub hidden: bool,
    /// The screen it is on: an `id` from `app.displays`.
    pub display: Option<i64>,
    /// Its content's width and height, in whole points, where the renderer
    /// says: a view switches to a narrow layout under a breakpoint.
    pub size: Option<(u32, u32)>,
}

impl Default for WindowState {
    fn default() -> Self {
        Self {
            id: None,
            platform: Platform::current(),
            titlebar: Titlebar::System,
            maximized: false,
            fullscreen: false,
            active: true,
            hidden: false,
            display: None,
            size: None,
        }
    }
}

impl WindowState {
    pub(crate) fn data(&self) -> Data {
        let mut fields = BTreeMap::from([
            ("platform".to_owned(), Data::from(self.platform.name())),
            ("titlebar".to_owned(), Data::from(self.titlebar.name())),
            ("maximized".to_owned(), Data::Bool(self.maximized)),
            ("fullscreen".to_owned(), Data::Bool(self.fullscreen)),
            ("active".to_owned(), Data::Bool(self.active)),
            ("hidden".to_owned(), Data::Bool(self.hidden)),
        ]);
        if let Some(id) = self.id.and_then(|id| i64::try_from(id).ok()) {
            fields.insert("id".to_owned(), Data::Integer(id));
        }
        if let Some(display) = self.display {
            fields.insert("display".to_owned(), Data::Integer(display));
        }
        if let Some((width, height)) = self.size {
            fields.insert("width".to_owned(), Data::Integer(width.into()));
            fields.insert("height".to_owned(), Data::Integer(height.into()));
        }
        Data::Map(fields)
    }
}
