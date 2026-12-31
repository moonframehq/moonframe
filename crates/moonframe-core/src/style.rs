//! Stylesheets: `app/style.luau` restyles elements on top of the layout the
//! modules describe. Rules match an element type (`panel`), a class
//! (`.card`), and optionally a state (`item:selected`, `button:hover`).
//! Elements opt into classes with `class` and add their own `style`.
//!
//! ```lua
//! return style {
//!   radius = 8,
//!   colors = {
//!     accent = { light = "#4f46e5", dark = "#818cf8" }, -- re-themes the app
//!     card = { light = "#ffffff", dark = "#1f1f23" },   -- a new name
//!   },
//!   rules = {
//!     panel = { radius = 10, margin = "small", background = "card", shadow = "small" },
//!     ["item:selected"] = { background = "accent/20", color = "accent" },
//!     [".danger"] = { color = "danger" },
//!   },
//! }
//! ```
//!
//! A mod can bring rules of its own under `styles`; they apply only to what
//! that mod draws. At each step the stylesheet's rule outranks the mod's, so
//! the app can always restyle an extension.
//!
//! A component brings default rules the same way, under `styles`; they
//! apply wherever it is used, under the mod's and the stylesheet's, so
//! `style.luau` restyles any component by its classes.
//!
//! Precedence, lowest first: type rules (the components', the mod's, then
//! the stylesheet's), class rules in the order the element lists them (each
//! the components', the mod's, then the stylesheet's), the element's
//! `style`, then its own keys such as `padding`.

mod read;

use {
    crate::{Border, FontSize, Weight, component::later::Later},
    std::{
        collections::{BTreeMap, HashMap},
        time::Duration,
    },
};

pub(crate) use read::{Edges, SHEET_KEYS, STYLE_KEYS, valid_name};
#[cfg(test)]
pub(crate) use read::{MAX_RULES, MAX_WITHIN_PER_BASE};

tokens! {
    /// A color the theme defines, so it follows light and dark mode.
    Token {
        Background = "background",
        Foreground = "foreground",
        Muted = "muted",
        MutedForeground = "muted-foreground",
        Sidebar = "sidebar",
        /// What panels and popovers are drawn on.
        Card = "card",
        Secondary = "secondary",
        Border = "border",
        Accent = "accent",
        AccentForeground = "accent-foreground",
        Success = "success",
        Warning = "warning",
        Danger = "danger",
        ListHover = "list-hover",
        ListActive = "list-active",
    }
}

tokens! {
    /// The theme's ready-made shadows; `none` removes one set by a rule below.
    ShadowPreset {
        None = "none",
        Small = "small",
        Medium = "medium",
        Large = "large",
    }
}

tokens! {
    /// What a rule can match besides classes. `panel-header` is the title
    /// bar of a panel, which has no element of its own.
    Part {
        Row = "row",
        Column = "column",
        Panel = "panel",
        PanelHeader = "panel-header",
        Pane = "pane",
        Text = "text",
        /// The marked spans of a `ui.text` (`marks`): `background`, `color`,
        /// `weight`.
        TextMark = "text-mark",
        Button = "button",
        Item = "item",
        Badge = "badge",
        Icon = "icon",
        Image = "image",
        Line = "line",
        Paths = "paths",
        /// A `ui.cells`'s box; its squares have the colors of their looks.
        Cells = "cells",
        RevisionTimeline = "revision-timeline",
        Hatch = "hatch",
        /// A `ui.progress`'s bar: `background` is the track, `color` (or
        /// `gradient`) the fill, `radius` the pill corners, `transition` the
        /// determinate easing.
        Progress = "progress",
        /// A `ui.map`'s box; its `color` strokes routes without their own.
        Map = "map",
        Terminal = "terminal",
        Browser = "browser",
        /// A `ui.document`'s box, which its page fills.
        Document = "document",
        /// A `ui.video`'s box.
        Video = "video",
        /// A `ui.machine`'s box, around a virtual machine's screen.
        Machine = "machine",
        View = "view",
        /// A `ui.luau`'s box, around its code or what it draws.
        Luau = "luau",
        Input = "input",
        /// An input's placeholder; its `color` colors it.
        InputPlaceholder = "input-placeholder",
        /// Selected text in an input; its `background` highlights it.
        InputSelection = "input-selection",
        /// An input's text cursor; its `background` colors it.
        InputCaret = "input-caret",
        Markdown = "markdown",
        /// Code in a `ui.markdown`, in blocks and inline: `background`,
        /// `color`, `border`, `radius`, `padding`.
        MarkdownCode = "markdown-code",
        /// A `ui.markdown`'s block quotes: `background`, `color`, `border`.
        MarkdownQuote = "markdown-quote",
        /// A `ui.markdown`'s `> [!NOTE]` alerts: `background`, `border`,
        /// `radius`, `padding`, and a `color` for their text.
        MarkdownAlert = "markdown-alert",
        /// A `ui.markdown`'s links: `color`, the underline's `border_color`,
        /// `border = "none"` for no underline; `:hover` changes `color`,
        /// `background` and `border_color`.
        MarkdownLink = "markdown-link",
        /// Matches of `find` in a `ui.markdown`: its `background`.
        MarkdownFind = "markdown-find",
        /// The current match of `find`: its `background`.
        MarkdownFindCurrent = "markdown-find-current",
        Divider = "divider",
        Popover = "popover",
        Tooltip = "tooltip",
        /// What follows the pointer while a row or column with `carry` is
        /// dragged: a box of its size.
        Carry = "carry",
        Overlay = "overlay",
        /// What dims the window behind an overlay with `backdrop = true`.
        OverlayBackdrop = "overlay-backdrop",
        List = "list",
    }
}

tokens! {
    /// Letter case a text is shown in, whatever its words.
    Case {
        Upper = "upper",
        Lower = "lower",
        None = "none",
    }
}

tokens! {
    /// A typeface role: the interface font or the fixed-width one terminals
    /// and code use.
    Font {
        Sans = "sans",
        Mono = "mono",
    }
}

tokens! {
    State {
        Hover = "hover",
        Selected = "selected",
        /// It has keyboard focus: an input.
        Focus = "focus",
        /// It takes no input: an input or a button.
        Disabled = "disabled",
    }
}

/// A box shadow: a preset, or layers as in CSS.
#[derive(Clone, Debug, PartialEq)]
pub enum Shadow {
    Preset(ShadowPreset),
    Layers(Vec<ShadowLayer>),
}

/// One layer of a CSS `box-shadow`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLayer {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    /// Drawn inside the element's edge instead of outside it.
    pub inset: bool,
}

tokens! {
    /// How a pane shows and hides when its `visible` changes.
    TransitionKind {
        /// Its size grows from or shrinks to nothing.
        Slide = "slide",
        /// It fades in or out, then takes or gives back its space.
        Fade = "fade",
        SlideFade = "slide-fade",
        /// A keyed child, at its full size, rises from below its box and
        /// sinks back out of it. The next one waits for it to be gone, so
        /// one sheet leaves before another comes up.
        Rise = "rise",
        /// A keyed child fades in where it is as its icons grow from their
        /// middle; a curve that goes past 1 takes them past their size.
        Pop = "pop",
        None = "none",
    }
}

/// An animation for a change of state: what moves, for how long, and how
/// its speed changes along the way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: Duration,
    pub curve: Curve,
    /// How long a change of state waits before it starts moving, as CSS's
    /// `transition-delay`: the second duration in `"fade 150ms 40ms"`.
    /// Staggered items each wait a little longer (see `Style::delay`).
    pub delay: Duration,
}

/// An easing curve, as in CSS: progress over time, both from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    /// A cubic Bézier from (0, 0) to (1, 1) through these control points.
    CubicBezier(f32, f32, f32, f32),
}

impl Curve {
    pub const EASE: Self = Self::CubicBezier(0.25, 0.1, 0.25, 1.0);
    pub const EASE_IN: Self = Self::CubicBezier(0.42, 0.0, 1.0, 1.0);
    pub const EASE_IN_OUT: Self = Self::CubicBezier(0.42, 0.0, 0.58, 1.0);
    pub const EASE_OUT: Self = Self::CubicBezier(0.0, 0.0, 0.58, 1.0);

    /// Progress at `time`, both from 0 to 1.
    pub fn at(&self, time: f32) -> f32 {
        let time = time.clamp(0.0, 1.0);
        match *self {
            Self::Linear => time,
            Self::CubicBezier(x1, y1, x2, y2) => {
                let bezier = |a: f32, b: f32, t: f32| {
                    3.0 * a * t * (1.0 - t).powi(2) + 3.0 * b * t.powi(2) * (1.0 - t) + t.powi(3)
                };
                // The curve is given by x (time); find its parameter, which
                // grows with x, by bisection, then read y (progress).
                let (mut low, mut high) = (0.0_f32, 1.0_f32);
                for _ in 0..32 {
                    let middle = (low + high) / 2.0;
                    if bezier(x1, x2, middle) < time {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                bezier(y1, y2, (low + high) / 2.0)
            },
        }
    }
}

/// An `0xRRGGBBAA` color for each mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shade {
    pub light: u32,
    pub dark: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Token(Token),
    Fixed(Shade),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub paint: Paint,
    /// From 0 to 1, multiplied into the paint's own alpha: `accent/20`.
    pub alpha: f32,
}

/// A linear gradient from one color to another, painted over the
/// background: `"180deg, #ffa53a, #ff6200"`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    /// The direction in degrees, as in CSS: 0 runs up, 90 right, 180 down.
    pub angle: f32,
    pub from: Color,
    pub to: Color,
}

/// Visual properties; each one unset unless a rule or the element sets it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub background: Option<Color>,
    /// A linear gradient instead of the flat background.
    pub gradient: Option<Gradient>,
    /// Text color; children inherit it.
    pub color: Option<Color>,
    pub border: Option<Border>,
    pub border_color: Option<Color>,
    /// Corner rounding: one radius, or each corner's.
    pub radius: Option<Corners>,
    pub padding: Sides,
    pub gap: Option<f32>,
    pub margin: Sides,
    pub shadow: Option<Shadow>,
    /// Text size, a step on the theme's scale or pixels; children inherit
    /// it. `font_size = 14` is read as `size = 14`.
    pub size: Option<FontSize>,
    /// The height of a line of text, a multiple of its size; children
    /// inherit it.
    pub line_height: Option<f32>,
    pub weight: Option<Weight>,
    /// Typeface; children inherit it.
    pub font: Option<Font>,
    /// Letter case of a `ui.text`: section headings in capitals.
    pub case: Option<Case>,
    pub opacity: Option<f32>,
    /// Width and height in pixels, under the element's own `width` and
    /// `height`: what a named state can change, as QML states do.
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// How a pane, popover or overlay animates when it shows or hides, how
    /// a keyed row or column arrives and goes, and how an element with a
    /// `state` moves from one state's look to the next.
    pub transition: Option<Transition>,
    /// Replaces the `transition`'s delay: what a component sets on each of
    /// a list's items, from its index, so they move one after another while
    /// the rules keep the transition itself.
    pub delay: Option<Duration>,
    /// Hides what overflows its box instead of drawing it outside: a
    /// sidebar whose width eases down to a rail clips its labels.
    pub clip: Option<bool>,
}

impl Style {
    /// Takes every property `over` sets.
    pub fn layer(&mut self, over: &Style) {
        macro_rules! take {
            ($($field:ident),+) => {
                $(if over.$field.is_some() {
                    self.$field = over.$field.clone();
                })+
            };
        }
        take!(
            background,
            gradient,
            color,
            border,
            border_color,
            radius,
            gap,
            shadow,
            size,
            line_height,
            weight,
            font,
            case,
            opacity,
            width,
            height,
            transition,
            delay,
            clip
        );
        self.padding.layer(&over.padding);
        self.margin.layer(&over.margin);
    }
}

/// Pixels for each edge. An unset edge falls through to the rule below, so
/// a class can change `top` alone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

impl Sides {
    pub fn all(value: f32) -> Self {
        Self {
            top: Some(value),
            right: Some(value),
            bottom: Some(value),
            left: Some(value),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn layer(&mut self, over: &Sides) {
        for (side, over) in [
            (&mut self.top, over.top),
            (&mut self.right, over.right),
            (&mut self.bottom, over.bottom),
            (&mut self.left, over.left),
        ] {
            if over.is_some() {
                *side = over;
            }
        }
    }
}

/// A radius for each corner, clockwise from the top left as in CSS.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub fn all(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }

    /// The radius when every corner has the same.
    pub fn uniform(&self) -> Option<f32> {
        let Self {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        } = *self;
        (top_right == top_left && bottom_right == top_left && bottom_left == top_left)
            .then_some(top_left)
    }
}

/// The classes an element opts into and the style it sets itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub class: Vec<String>,
    pub style: Style,
    /// The state of the view's own naming it is in, which `:<state>` rules
    /// match: `state = "open"` takes `.drawer:open`. With a `transition`,
    /// a change of state moves between the two looks.
    pub state: Option<String>,
    /// The line of the module's source that built the element, for the
    /// inspector to point at.
    pub line: Option<u32>,
}

/// The style for an element at rest, and what changes under the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolved {
    pub base: Style,
    pub hover: Style,
    /// What it answers to as the ancestor a `.a:hover .b` rule names: the
    /// last of its element type and classes some rule names so.
    pub group: Option<String>,
    /// What changes while the nearest ancestor answering to each name is
    /// under the pointer, from `.a:hover .b` rules: the pencil a row shows.
    pub within_hover: Vec<(String, Style)>,
}

/// The states an element is in when its style is resolved: which of the
/// `:selected`, `:focus` and `:disabled` rules apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct States {
    /// A list row that is the current choice (`ui.item`).
    pub selected: bool,
    /// It has keyboard focus (`ui.input`).
    pub focus: bool,
    /// It takes no input (`ui.input`, `ui.button`).
    pub disabled: bool,
}

/// Color names a stylesheet defines, beside the theme's own.
pub(crate) type Palette = BTreeMap<String, Shade>;

/// The speeds every stylesheet has, which `speeds` can redefine.
const DEFAULT_SPEEDS: &[(&str, u64)] = &[("fast", 120), ("normal", 220), ("slow", 400)];

/// What a stylesheet names for values to refer to: colors, animation
/// speeds, and how fast every animation runs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Names {
    pub(crate) colors: Palette,
    pub(crate) speeds: BTreeMap<String, Duration>,
    /// Divides every duration: 2 is twice as fast, 0 turns animations off.
    pub(crate) animation_speed: f32,
    /// The components whose rules are not in the stylesheet yet.
    pub(crate) later: Later,
}

impl Names {
    /// Before any stylesheet: no colors of its own, the default speeds.
    pub(crate) const NONE: Self = Self {
        colors: BTreeMap::new(),
        speeds: BTreeMap::new(),
        animation_speed: 1.0,
        later: Later::NONE,
    };

    /// A named speed, the stylesheet's or a default one.
    pub(crate) fn speed(&self, name: &str) -> Option<Duration> {
        self.speeds.get(name).copied().or_else(|| {
            DEFAULT_SPEEDS
                .iter()
                .find(|(default, _)| *default == name)
                .map(|(_, milliseconds)| Duration::from_millis(*milliseconds))
        })
    }

    /// A duration as the app runs it, after `animation_speed`.
    pub(crate) fn scaled(&self, duration: Duration) -> Duration {
        if self.animation_speed == 0.0 {
            Duration::ZERO
        } else {
            // `div_f32` panics past `Duration::MAX`; the reader keeps the
            // speed off tiny values, and this keeps a slip from crashing.
            Duration::try_from_secs_f64(duration.as_secs_f64() / f64::from(self.animation_speed))
                .unwrap_or(Duration::MAX)
        }
    }
}

impl Default for Names {
    fn default() -> Self {
        Self::NONE
    }
}

/// What a rule matches: an element type or a class, maybe in a state.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Selector {
    base: Base,
    state: Option<Pseudo>,
}

/// A rule's key as written: a selector, or one inside a hovered ancestor
/// (`.row:hover .pencil`, whose inner selector has no state).
pub(crate) struct Key {
    selector: Selector,
    within: Option<Base>,
}

/// A selector's state: one the app knows (`hover`), or one a view names
/// and puts an element in with `state`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pseudo {
    Known(State),
    Named(String),
}

impl Pseudo {
    fn name(&self) -> &str {
        match self {
            Self::Known(state) => state.name(),
            Self::Named(name) => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Base {
    Part(Part),
    Class(String),
}

impl Base {
    /// As a selector writes it, `row` or `.card`: also the name an
    /// ancestor answers to for `.card:hover .pencil`.
    fn name(&self) -> String {
        match self {
            Self::Part(part) => part.name().to_owned(),
            Self::Class(class) => format!(".{class}"),
        }
    }
}

/// Styles by selector: the stylesheet's `rules`, or a mod's `styles`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    map: BTreeMap<Selector, Style>,
    /// `.a:hover .b` rules: by what they change (`.b`), then by the
    /// hovered ancestor (`.a`) in `Base` order, with its selector name
    /// cached beside the style so `resolve_in` never formats it again.
    within: BTreeMap<Base, BTreeMap<Base, (String, Style)>>,
    /// The ancestors those rules name, each with its selector name ready so
    /// `resolve_in` never formats it again.
    ancestors: BTreeMap<Base, String>,
}

impl Rules {
    /// Whether `key` can be inserted without exceeding `limit` hovered
    /// ancestors for its inner selector.
    pub(crate) fn can_insert_within(&self, key: &Key, limit: usize) -> bool {
        let Some(within) = &key.within else {
            return true;
        };
        let Some(ancestors) = self.within.get(&key.selector.base) else {
            return limit > 0;
        };
        ancestors.len() < limit || ancestors.contains_key(within)
    }

    /// Adds the rule `key` as its own, over any it had.
    pub(crate) fn insert(&mut self, key: Key, style: Style) {
        match key.within {
            None => {
                self.map.insert(key.selector, style);
            },
            Some(within) => {
                let name = within.name();
                self.ancestors.insert(within.clone(), name.clone());
                self.within
                    .entry(key.selector.base)
                    .or_default()
                    .insert(within, (name, style));
            },
        }
    }

    /// Each selector, as a stylesheet writes it: `.tab:selected`.
    pub fn selectors(&self) -> Vec<String> {
        let plain = self.map.keys().map(|selector| {
            let base = selector.base.name();
            match &selector.state {
                Some(state) => format!("{base}:{}", state.name()),
                None => base,
            }
        });
        let within = self.within.iter().flat_map(|(base, ancestors)| {
            ancestors
                .values()
                .map(move |(within, _)| format!("{within}:hover {}", base.name()))
        });
        plain.chain(within).collect()
    }

    /// Whether any rule moves: a transition that plays, on a pane, an
    /// overlay, a keyed stack or a change of state.
    pub fn animated(&self) -> bool {
        self.map.values().any(|style| {
            style.transition.is_some_and(|transition| {
                transition.kind != TransitionKind::None && !transition.duration.is_zero()
            })
        })
    }

    /// Whether a rule styles the class `name`, in any state.
    pub(crate) fn styles_class(&self, name: &str) -> bool {
        let named = |base: &Base| matches!(base, Base::Class(class) if class == name);
        self.map.keys().any(|selector| named(&selector.base))
            || self.within.keys().any(named)
            || self.ancestors.keys().any(named)
    }

    /// Whether a rule styles the named state `name`.
    pub(crate) fn styles_state(&self, name: &str) -> bool {
        self.map.keys().any(|selector| match &selector.state {
            Some(Pseudo::Named(state)) => state == name,
            Some(Pseudo::Known(state)) => state.name() == name,
            None => false,
        })
    }

    /// Takes every rule `over` has, each laid over the same selector's here.
    pub(crate) fn layer(&mut self, over: &Rules) {
        for (selector, style) in &over.map {
            self.map.entry(selector.clone()).or_default().layer(style);
        }
        for (base, ancestors) in &over.within {
            let here = self.within.entry(base.clone()).or_default();
            for (within, (name, style)) in ancestors {
                here.entry(within.clone())
                    .or_insert_with(|| (name.clone(), Style::default()))
                    .1
                    .layer(style);
            }
        }
        self.ancestors.extend(
            over.ancestors
                .iter()
                .map(|(base, name)| (base.clone(), name.clone())),
        );
    }

    fn get(&self, base: &Base, state: Option<State>) -> Option<&Style> {
        self.map.get(&Selector {
            base: base.clone(),
            state: state.map(Pseudo::Known),
        })
    }

    fn get_named(&self, base: &Base, state: &str) -> Option<&Style> {
        self.map.get(&Selector {
            base: base.clone(),
            state: Some(Pseudo::Named(state.to_owned())),
        })
    }

    /// The `.a:hover <base>` rules, in `Base` order with cached ancestor names.
    fn within_hover(&self, base: &Base) -> Option<&BTreeMap<Base, (String, Style)>> {
        self.within.get(base).filter(|map| !map.is_empty())
    }

    /// Declared style for an exact part selector and optional state (`selected`,
    /// `focus`, `disabled`, `hover`, or a named state) without merging resting
    /// rules. Used on demand by causal style provenance.
    pub(crate) fn rule_for_part(&self, part: Part, state: Option<&str>) -> Option<&Style> {
        self.rule_for_base(&Base::Part(part), state)
    }

    /// Declared style for an exact class selector and optional state without
    /// merging resting rules. Used on demand by causal style provenance.
    pub(crate) fn rule_for_class(&self, class: &str, state: Option<&str>) -> Option<&Style> {
        self.rule_for_base(&Base::Class(class.to_owned()), state)
    }

    fn rule_for_base(&self, base: &Base, state: Option<&str>) -> Option<&Style> {
        match state {
            None => self.get(base, None),
            Some(name) => match State::parse(name) {
                Some(known) => self.get(base, Some(known)),
                None => self.get_named(base, name),
            },
        }
    }

    /// Ancestor selector names (e.g. `".row"`, `"panel"`) for `.a:hover <base>`
    /// rules matching a part or class, sorted deterministically.
    pub(crate) fn within_hover_ancestors(
        &self,
        part: Option<Part>,
        class: Option<&str>,
    ) -> Vec<&str> {
        let base = match (part, class) {
            (Some(part), None) => Base::Part(part),
            (None, Some(class)) => Base::Class(class.to_owned()),
            _ => return Vec::new(),
        };
        let mut names: Vec<&str> = self
            .within_hover(&base)
            .into_iter()
            .flat_map(|map| map.values().map(|(name, _)| name.as_str()))
            .collect();
        names.sort_unstable();
        names
    }
}

/// `mono = { ... }` in the stylesheet: the fixed-width font. What is left
/// out keeps the app's default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MonoFont {
    pub family: Option<String>,
    pub size: Option<f32>,
    /// From 100 (thin) to 900 (black); 400 is regular.
    pub weight: Option<f32>,
    /// Terminal line height as a multiple of the size.
    pub line_height: Option<f32>,
    /// Fonts to look in, in order, for characters the family lacks, such
    /// as a Nerd Font's icons. `None` keeps the default list.
    pub fallbacks: Option<Vec<String>>,
    /// Whether ligatures such as `->` join; `None` keeps the font's own.
    pub ligatures: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stylesheet {
    pub font_size: Option<f32>,
    pub font_family: Option<String>,
    /// The fixed-width font terminals and `font = "mono"` text use.
    pub mono: MonoFont,
    /// The theme's corner radius, which buttons and other controls use.
    pub radius: Option<f32>,
    /// Theme colors replaced for the whole app.
    pub overrides: Vec<(Token, Shade)>,
    /// Which look each kind of component takes, by kind: `looks = { tabs =
    /// "cards" }`. Views see it as `app.looks`; a component's own prop wins.
    pub looks: BTreeMap<String, String>,
    names: Names,
    pub(crate) rules: Rules,
    /// Every component's `styles`, under each mod's and the stylesheet's.
    pub(crate) components: Rules,
}

impl Stylesheet {
    pub(crate) fn names(&self) -> &Names {
        &self.names
    }

    /// Has [`Later::take`] name `later`'s components as views draw them.
    pub(crate) fn wait_for(&mut self, later: Later) {
        self.names.later = later;
    }

    /// Whether a renderer should animate changes with its own default motion.
    pub fn animations_enabled(&self) -> bool {
        self.names.animation_speed > 0.0
    }

    /// A duration as the app runs it, after `animation_speed`: zero when
    /// animations are off.
    pub fn scaled(&self, duration: Duration) -> Duration {
        self.names.scaled(duration)
    }

    /// The style for a `part` with `look`, `selected` or not, drawn by a mod
    /// whose own rules are `local`.
    pub fn resolve(&self, part: Part, look: &Look, selected: bool, local: &Rules) -> Resolved {
        let states = States {
            selected,
            ..States::default()
        };
        self.resolve_in(part, look, states, local)
    }

    /// The style for a `part` with `look` in `states`. At each selector the
    /// states layer over its resting rule (`selected`, then the look's own
    /// named `state`, then `focus`, then `disabled`); a disabled element has
    /// no hover.
    pub fn resolve_in(&self, part: Part, look: &Look, states: States, local: &Rules) -> Resolved {
        let mut resolved = Resolved::default();
        let mut first_within: Option<&BTreeMap<Base, (String, Style)>> = None;
        let mut more_within: Vec<&BTreeMap<Base, (String, Style)>> = Vec::new();
        let bases =
            std::iter::once(Base::Part(part)).chain(look.class.iter().cloned().map(Base::Class));
        let active = [
            (states.selected, State::Selected),
            (states.focus, State::Focus),
            (states.disabled, State::Disabled),
        ];
        for base in bases {
            for rules in [&self.components, local, &self.rules] {
                if let Some(style) = rules.get(&base, None) {
                    resolved.base.layer(style);
                }
                for (index, (on, state)) in active.into_iter().enumerate() {
                    if on && let Some(style) = rules.get(&base, Some(state)) {
                        resolved.base.layer(style);
                    }
                    // A named state goes after `selected`.
                    if index == 0
                        && let Some(named) = &look.state
                        && let Some(style) = rules.get_named(&base, named)
                    {
                        resolved.base.layer(style);
                    }
                }
                if !states.disabled
                    && let Some(style) = rules.get(&base, Some(State::Hover))
                {
                    resolved.hover.layer(style);
                }
                // Most stylesheets name no hovered ancestor: nothing to look
                // up then.
                if rules.ancestors.is_empty() {
                    continue;
                }
                if let Some(name) = rules.ancestors.get(&base) {
                    resolved.group = Some(name.clone());
                }
                if !states.disabled
                    && let Some(within) = rules.within_hover(&base)
                {
                    if first_within.is_none() {
                        first_within = Some(within);
                    } else {
                        more_within.push(within);
                    }
                }
            }
        }
        if let Some(first) = first_within {
            collect_within_hover(&mut resolved.within_hover, first, &more_within);
        }
        resolved.base.layer(&look.style);
        resolved
    }
}

/// Copies or layers matched `.a:hover .b` rule maps into `out` in linear time
/// without per-rule name formatting or quadratic scans.
#[inline(never)]
fn collect_within_hover(
    out: &mut Vec<(String, Style)>,
    first: &BTreeMap<Base, (String, Style)>,
    rest: &[&BTreeMap<Base, (String, Style)>],
) {
    if rest.is_empty() {
        out.reserve_exact(first.len());
        for (name, style) in first.values() {
            out.push((name.clone(), style.clone()));
        }
        return;
    }
    out.reserve(first.len());
    let mut by_name: HashMap<&str, usize> = HashMap::with_capacity(first.len());
    for map in std::iter::once(first).chain(rest.iter().copied()) {
        for (name, style) in map.values() {
            match by_name.get(name.as_str()).copied() {
                Some(at) => out[at].1.layer(style),
                None => {
                    by_name.insert(name.as_str(), out.len());
                    out.push((name.clone(), style.clone()));
                },
            }
        }
    }
}
