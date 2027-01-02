//! The type of each element key, by hand: by element and key where one
//! element reads a key its own way, else by key. A key not listed here is
//! [`KeyType::Any`]; the reader still checks it.

use crate::{
    Align, Anchor, Arrow, Axis, Border, BrowserCommand, CarryModifier, Case, Command, Cursor,
    Direction, Dots, Element, Fit, Font, Justify, ListScrollbar, MachineFit, MapProvider, Part,
    PinShape, Placement, ReasonDisplay, RowFit, Scroll, ShadowPreset, Side, Space, Surface,
    TerminalBackend, TerminalEngine, TextSize, TimelineEmphasis, TimelineLabels, TimelineSide,
    Token, Tone, TransitionKind, TravelMode, Variant, VideoFilter, Weight,
    schema::{KeyType, TokenSet},
    style::State,
};

/// The token set of a `tokens!` enum, named as the enum is.
macro_rules! token_set {
    ($ty:ident) => {
        TokenSet {
            name: stringify!($ty),
            names: $ty::NAMES,
        }
    };
}

/// The token sets the schema lists: those view keys and style rules take.
pub(super) fn token_sets() -> Vec<TokenSet> {
    vec![
        // keep-sorted start
        token_set!(Align),
        token_set!(Anchor),
        token_set!(Arrow),
        token_set!(Axis),
        token_set!(Border),
        token_set!(BrowserCommand),
        token_set!(CarryModifier),
        token_set!(Case),
        token_set!(Command),
        token_set!(Cursor),
        token_set!(Direction),
        token_set!(Dots),
        token_set!(Element),
        token_set!(Fit),
        token_set!(Font),
        token_set!(Justify),
        token_set!(ListScrollbar),
        token_set!(MachineFit),
        token_set!(MapProvider),
        token_set!(Part),
        token_set!(PinShape),
        token_set!(Placement),
        token_set!(ReasonDisplay),
        token_set!(RowFit),
        token_set!(Scroll),
        token_set!(ShadowPreset),
        token_set!(Side),
        token_set!(Space),
        token_set!(State),
        token_set!(Surface),
        token_set!(TerminalBackend),
        token_set!(TerminalEngine),
        token_set!(TextSize),
        token_set!(TimelineEmphasis),
        token_set!(TimelineLabels),
        token_set!(TimelineSide),
        token_set!(Token),
        token_set!(Tone),
        token_set!(TransitionKind),
        token_set!(TravelMode),
        token_set!(Variant),
        token_set!(VideoFilter),
        token_set!(Weight),
        // keep-sorted end
    ]
}

/// Widths, heights and pane sizes, as the reader bounds them.
const PIXELS: KeyType = number(0.0, 100_000.0);

const fn number(min: f64, max: f64) -> KeyType {
    KeyType::Number {
        min: Some(min),
        max: Some(max),
    }
}

/// Whether `element` reads `key` only to say why it takes none: a row and a
/// column share a reader, and only a row can `fit`.
pub(super) fn refused(element: &str, key: &str) -> bool {
    matches!((element, key), ("column", "fit"))
}

/// The type of `key` on the element `element`.
pub(super) fn key_type(element: &str, key: &str) -> KeyType {
    use KeyType::*;
    match (element, key) {
        ("hatch", "gap") => number(2.0, 64.0),
        ("progress", "value") => number(0.0, 1.0),
        ("progress", "busy") => Bool,
        ("row", "fit") => Tokens(token_set!(RowFit)),
        ("popover", "gap") => number(0.0, 1000.0),
        ("popover", "align") => Tokens(token_set!(Anchor)),
        ("popover", "side") => Tokens(token_set!(Side)),
        ("revision_timeline", "side") => Tokens(token_set!(TimelineSide)),
        ("revision_timeline", "labels") => Tokens(token_set!(TimelineLabels)),
        ("revision_timeline", "card_width") => number(48.0, 640.0),
        ("revision_timeline", "emphasis") => Tokens(token_set!(TimelineEmphasis)),
        ("revision_timeline", "inset") => number(0.0, 1000.0),
        ("revision_timeline", "selected") => String,
        ("revision_timeline", "spread") => number(0.0, 5.0),
        ("revision_timeline", "summary_lines") => number(1.0, 12.0),
        ("revision_timeline", "tick_width") => number(1.0, 128.0),
        ("revision_timeline", "tick_height") => number(0.5, 16.0),
        ("pane", "size" | "reset" | "min" | "max") => PIXELS,
        ("line", "min" | "max" | "baseline") => number(-1.0e12, 1.0e12),
        ("line", "area") => Bool,
        ("line", "stroke") => number(0.5, 8.0),
        ("cells", "cells") => String,
        ("cells", "columns") => number(1.0, 1000.0),
        ("cells", "size") => number(1.0, 256.0),
        ("cells", "gap") => number(0.0, 64.0),
        ("cells", "radius") => number(0.0, 128.0),
        ("line", "points") => Any,
        ("text", "reason_display") => Tokens(token_set!(ReasonDisplay)),
        ("text", "lines") => number(1.0, 100.0),
        ("image", "zoom") => number(0.001, 1000.0),
        ("map", "bearing") => number(-360.0, 360.0),
        ("map", "provider") => Tokens(token_set!(MapProvider)),
        ("markdown", "scroll") => Bool,
        ("terminal", "draft") => String,
        ("terminal", "engine") => Tokens(token_set!(TerminalEngine)),
        ("terminal", "backend") => Tokens(token_set!(TerminalBackend)),
        ("machine", "fit") => Tokens(token_set!(MachineFit)),
        ("machine", "fps") => number(0.2, 10.0),
        ("machine", "control") => Bool,
        ("machine", "host") => String,
        ("machine", "status") => Data,
        ("video", "filter") => Tokens(token_set!(VideoFilter)),
        ("video", "black") => number(0.0, 65535.0),
        ("video", "white") => number(0.001, 65535.0),
        ("video", "gain") => number(0.0, 1000.0),
        ("video", "gamma") => number(0.1, 10.0),
        ("icon", "name") => Icon,
        ("list", "range") => Data,
        ("input", "caret") => OneOf(vec![String, number(0.0, 1_048_576.0)]),
        ("list", "row") => Function,
        ("list", "row_height") => OneOf(vec![number(1.0, 10_000.0), Function, Data]),
        ("list", "count") => number(0.0, 10_000_000.0),
        ("document", "html" | "src") => String,
        ("document", "link" | "scroll" | "select" | "change" | "done") => Data,
        ("document", "scroll_to") => OneOf(vec![number(0.0, 1.0e9), String, Data]),
        ("document", "editable") => Bool,
        ("list", "scroll_to") => OneOf(vec![number(1.0, 10_000_000.0), Data]),
        ("list", "scrollbar") => OneOf(vec![Bool, Tokens(token_set!(ListScrollbar))]),
        (_, key) => by_key(key),
    }
}

/// The type a key has wherever [`key_type`] does not say otherwise.
fn by_key(key: &str) -> KeyType {
    use KeyType::*;
    match key {
        "accessibility_label" => String,
        "asks" => OneOf(vec![String, False]),
        "actions" | "overlay" => Elements,
        "align" | "self_align" => Tokens(token_set!(Align)),
        "anchor_clicks" | "backdrop" | "dashed" | "disabled" | "divider" | "drag" | "extended"
        | "fixed" | "focus" | "follow" | "glide" | "grow" | "held" | "hug" | "lazy" | "mono"
        | "multiline" | "open" | "private" | "prose" | "scrollbar" | "selected" | "shrink"
        | "small" | "spin" | "spread" | "strike" | "truncate" | "typewriter" | "visible"
        | "wrap" => Bool,
        "badge" | "browser" | "carry_label" | "class" | "code" | "component" | "copy" | "cwd"
        | "detail" | "fly" | "folder" | "id" | "key" | "label" | "mod" | "name" | "placeholder"
        | "src" | "state" | "storage" | "syntax" | "text" | "title" | "to" | "tooltip" | "url"
        | "value" => String,
        "accept" | "at_end" | "blur" | "capture" | "carry" | "carry_end" | "change" | "context"
        | "declaration" | "dismiss" | "drop" | "exit" | "force" | "found" | "hold" | "hover"
        | "image" | "landed" | "link" | "loading" | "locate" | "measure" | "move" | "msg"
        | "navigate" | "outline" | "outside" | "pointer" | "props" | "reach_end" | "resize"
        | "rotate" | "routed" | "scroll_end" | "scrolled" | "section" | "select" | "selection"
        | "semantic" | "smart_zoom" | "submit" | "swipe" | "wheel" => Data,
        "border" => OneOf(vec![Bool, Tokens(token_set!(Border))]),
        "carry_on" => Tokens(token_set!(CarryModifier)),
        "color" => Color,
        "command" => OneOf(vec![
            Tokens(token_set!(Command)),
            Tokens(token_set!(BrowserCommand)),
        ]),
        "content" => Element,
        "cursor" => Tokens(token_set!(Cursor)),
        "direction" => Tokens(token_set!(Direction)),
        "dots" => Tokens(token_set!(Dots)),
        "fit" => Tokens(token_set!(Fit)),
        "gap" | "padding" => Tokens(token_set!(Space)),
        "icon" => Icon,
        "justify" => Tokens(token_set!(Justify)),
        "lines" | "rows" | "max_rows" | "line" | "find_index" | "zoom" | "stroke" => Number {
            min: None,
            max: None,
        },
        "place" => Tokens(token_set!(Placement)),
        "scroll" => OneOf(vec![Bool, Tokens(token_set!(Scroll))]),
        "scroll_to" => OneOf(vec![
            Number {
                min: Some(1.0),
                max: None,
            },
            String,
            Data,
        ]),
        "size" => OneOf(vec![
            Tokens(token_set!(TextSize)),
            number(
                *crate::TEXT_PIXELS.start() as f64,
                *crate::TEXT_PIXELS.end() as f64,
            ),
        ]),
        "style" => Style,
        "surface" => Tokens(token_set!(Surface)),
        "tone" => Tokens(token_set!(Tone)),
        "variant" => Tokens(token_set!(Variant)),
        "weight" => Tokens(token_set!(Weight)),
        "width" | "height" | "max_width" | "max_height" | "reach_end_within" => PIXELS,
        _ => Any,
    }
}
