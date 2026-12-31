//! Text fields, and the key chords they take over.

use super::*;

/// A text field the host edits: single-line, or several lines with
/// `multiline`. The host keeps what the user typed by the drawing mod and
/// `id` (or the field's place in the tree), so it survives re-renders and
/// reloads; `value` replaces it only when the mod passes a new one.
#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub look: Look,
    /// Keeps the text across renders; without one, the field's path.
    pub id: Option<String>,
    /// The text to show, applied when it differs from the last value the
    /// mod passed, so a mod can set or clear it; otherwise the user's text
    /// stands.
    pub value: Option<String>,
    pub placeholder: Option<String>,
    /// The mod the messages go to; the drawing mod when unset.
    pub to: Option<String>,
    /// Sent on each edit, shaped by [`Input::message`].
    pub change: Option<Data>,
    /// Sent when the selection/caret moves, with the text and caret.
    pub select: Option<Data>,
    /// Sent on Enter (single-line), or ⌘/Ctrl-Enter (multiline), or Enter
    /// in a multiline field with [`Input::enter_submits`].
    pub submit: Option<Data>,
    /// A multiline field sends `submit` on Enter and makes a new line on
    /// Shift-Enter, as a chat's composer does; otherwise Enter makes a new
    /// line and ⌘/Ctrl-Enter submits.
    pub enter_submits: bool,
    /// What was sent before, oldest first: Up with the caret on the first
    /// line recalls the one before what the field shows, Down on the last
    /// line the one after, and past the newest the text being written.
    pub history: Vec<String>,
    /// Sent with the text when the field loses keyboard focus: a title
    /// edited in place is saved as the user clicks away.
    pub blur: Option<Data>,
    /// Keys that send a message instead of editing while the field has focus.
    pub keys: Vec<(KeyChord, Data)>,
    /// Takes every chord pressed in it, sent with `keys` set to its name,
    /// instead of editing: a field that records a shortcut.
    pub capture: Option<Data>,
    pub multiline: bool,
    /// Visible lines of a multiline field; it scrolls past them.
    pub rows: u32,
    /// A multiline field grows from `rows` with its lines up to this many,
    /// then scrolls: a comment box, a title that wraps.
    pub max_rows: Option<u32>,
    pub disabled: bool,
    /// Take keyboard focus when it appears, or when this turns true.
    pub focus: bool,
    /// Use the monospace font.
    pub mono: bool,
    /// A password: drawn as bullets, and never copied or cut.
    pub secret: bool,
    /// Shown as it is typed, but left out of a recording of the window.
    pub private: bool,
    /// Sent with the files or picture pasted into it; a paste of text
    /// edits as usual.
    pub paste: Option<Data>,
    /// A long text pasted into a field with `paste` is saved to a file and
    /// sent as one, not typed into the field.
    pub paste_long: bool,
    /// Sent with the files dropped on it, and where in its text.
    pub drop: Option<Data>,
    /// The `ui.browser` this field is the address bar of: Enter loads the
    /// typed address there (see [`typed_address`]), focus selects the
    /// text, and Escape puts back the page's address.
    pub browser: Option<String>,
    pub width: Option<f32>,
    pub grow: bool,
    /// A writing field: markdown is styled as it is typed (headings bold,
    /// emphasis slanted, markup faded) and lines wrap at the field's width.
    pub prose: bool,
    /// Focus on the sentence or paragraph being written: the rest fades.
    pub dim: Option<Dim>,
    /// Keep the line being written in the middle of the field, as a
    /// typewriter keeps its line, scrolling the text instead of the caret.
    pub typewriter: bool,
    /// A code editor for this language (`"luau"`, `"rust"`): colored as
    /// it is typed, with line numbers and indenting by the language.
    pub code: Option<String>,
    /// A code editor's caret goes to this line (from 1), scrolled into
    /// view, when it changes or the field takes a new `value`.
    pub line: Option<u32>,
    /// Where the caret goes when the field takes a new `value`, or when
    /// this changes: after a recalled line, rather than before it; or the
    /// range it selects.
    pub caret: Option<Caret>,
    /// Other writers' byte offsets. These never change the selection.
    pub remote_carets: Vec<usize>,
    /// Tab and shift-Tab select the next and the previous `[…]` span in
    /// the text (Tab moves on as usual past the last), and a new `value`
    /// without a `caret` selects its first: a prompt's placeholders.
    pub placeholders: bool,
    /// `{ start, end }` pairs of character positions in the text (1-based,
    /// inclusive), drawn marked as `ui.text`'s `marks` are: an @name a
    /// draft mentions. [`Input::mark_ranges`] places them in the text the
    /// field holds.
    pub marks: Vec<Vec<i64>>,
    /// Sent with `fraction` as the text scrolls (a multiline field).
    pub scrolled: Option<Data>,
    /// Where to scroll the text to; a new one scrolls.
    pub scroll_at: Option<ScrollAt>,
}

/// Where a mod puts a field's caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caret {
    /// Before the first character.
    Start,
    /// After the last character.
    End,
    /// This many bytes in, as `change` and `select` count them.
    At(usize),
    /// The bytes from the first to the second selected (`{ start, end }`).
    Range(usize, usize),
}

impl Caret {
    /// Its offset in `text`, in bytes: past the end it is the end, and off
    /// a character's edge it moves back to it.
    /// A range's is its end, where the caret stands as it is selected.
    pub fn offset(self, text: &str) -> usize {
        let at = match self {
            Self::Start => 0,
            Self::End => text.len(),
            Self::At(at) | Self::Range(_, at) => at,
        };
        edge(text, at)
    }

    /// What it selects in `text`, in bytes: empty for a caret alone; a
    /// range in order, within the text and on characters' edges.
    pub fn range(self, text: &str) -> std::ops::Range<usize> {
        match self {
            Self::Range(start, end) => edge(text, start.min(end))..edge(text, start.max(end)),
            caret => {
                let at = caret.offset(text);
                at..at
            },
        }
    }
}

/// `at` in `text`: past the end it is the end, and off a character's edge
/// it moves back to it.
fn edge(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// What a writing field keeps in full while the rest of its text fades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dim {
    /// The sentence the caret is in.
    Sentence,
    /// The paragraph the caret is in: lines up to a blank one.
    Paragraph,
}

impl Input {
    /// Lines a multiline field shows without `rows`.
    pub const DEFAULT_ROWS: u32 = 3;
    /// Most entries a field's `history` holds; older ones are left out.
    pub const MAX_HISTORY: usize = 200;
    /// Most `rows` a field can ask for.
    pub const MAX_ROWS: u32 = 200;

    /// The lines a multiline field shows holding `text`: `rows`, or with
    /// `max_rows` as many as its lines up to that.
    pub fn visible_rows(&self, text: &str) -> u32 {
        let Some(most) = self.max_rows else {
            return self.rows;
        };
        let lines = u32::try_from(text.split('\n').count()).unwrap_or(u32::MAX);
        lines.clamp(self.rows, most.max(self.rows))
    }

    /// Its `marks` as byte ranges into `text`, what the field holds now
    /// (a keystroke may be ahead of the mod): in order, apart, and cut at
    /// its end.
    pub fn mark_ranges(&self, text: &str) -> Vec<std::ops::Range<usize>> {
        text_marks::byte_ranges(text, &self.marks).unwrap_or_default()
    }

    /// Where files let go at the byte `offset` of `text` land: there, or
    /// at the nearer edge of the mark it is inside, so what is written
    /// splits none.
    pub fn drop_offset(&self, text: &str, offset: usize) -> usize {
        let mut ranges = text_marks::each_byte_range(text, &self.marks).unwrap_or_default();
        ranges.sort_by_key(|range| range.start);
        // Those that overlap are one, and two that only touch keep the edge
        // between them. In order, so one that starts later than the offset
        // can't reach it.
        let mut around: Option<std::ops::Range<usize>> = None;
        for range in ranges {
            match &mut around {
                Some(last) if range.start < last.end => last.end = last.end.max(range.end),
                Some(last) if offset < last.end => break,
                _ => around = Some(range),
            }
        }
        match around {
            Some(range) if range.start < offset && offset < range.end => {
                if range.end - offset < offset - range.start {
                    range.end
                } else {
                    range.start
                }
            },
            _ => offset,
        }
    }

    /// What the field sends for `msg` when its text is `value` with the
    /// caret `caret` bytes in: the message [`Input::message`] makes, with
    /// `caret` added, so a mod can tell what was typed just before it (an
    /// `@name` to complete).
    pub fn message_at(msg: &Data, value: &str, caret: usize) -> Data {
        let caret = Data::Integer(i64::try_from(caret).unwrap_or(i64::MAX));
        match Self::message(msg, value) {
            Data::Map(mut entries) => {
                entries.insert("caret".to_owned(), caret);
                Data::Map(entries)
            },
            other => other,
        }
    }

    /// What a selection movement sends: [`Input::message_at`], with
    /// `selected`, the bytes selected, added.
    pub fn selection_message(msg: &Data, value: &str, caret: usize, selected: usize) -> Data {
        let selected = Data::Integer(i64::try_from(selected).unwrap_or(i64::MAX));
        match Self::message_at(msg, value, caret) {
            Data::Map(mut entries) => {
                entries.insert("selected".to_owned(), selected);
                Data::Map(entries)
            },
            other => other,
        }
    }

    /// What files dropped `caret` bytes into its text send:
    /// [`Input::message_at`], with `paths` added.
    pub fn drop_message(msg: &Data, value: &str, caret: usize, paths: &[PathBuf]) -> Data {
        match Self::message_at(msg, value, caret) {
            Data::Map(mut entries) => {
                let paths = paths
                    .iter()
                    .map(|path| Data::String(path.to_string_lossy().into_owned()))
                    .collect();
                entries.insert("paths".to_owned(), Data::List(paths));
                Data::Map(entries)
            },
            other => other,
        }
    }

    /// Whether the host edits it as prose rather than plain text: any of
    /// `prose`, `dim` or `typewriter`.
    pub fn writing(&self) -> bool {
        self.prose || self.dim.is_some() || self.typewriter
    }

    /// What the field sends for `msg` when its text is `value`: a table
    /// `msg` is copied with `value` set; anything else becomes
    /// `{ msg = msg, value = value }`.
    pub fn message(msg: &Data, value: &str) -> Data {
        let value = Data::String(value.to_owned());
        match msg {
            Data::Map(entries) => {
                let mut entries = entries.clone();
                entries.insert("value".to_owned(), value);
                Data::Map(entries)
            },
            other => Data::Map(
                [
                    ("msg".to_owned(), other.clone()),
                    ("value".to_owned(), value),
                ]
                .into(),
            ),
        }
    }
}

/// A key and the modifiers held with it, named as GPUI names keystrokes:
/// `up`, `escape`, `shift-tab`, `ctrl-n`, `secondary-enter`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChord {
    /// GPUI's name for the key: a lowercase letter, digit or punctuation
    /// mark, or one of [`KEY_NAMES`].
    pub key: String,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// ⌘ on macOS, the Windows or Super key elsewhere.
    pub cmd: bool,
    /// ⌘ on macOS, Ctrl elsewhere: the one to use for shortcuts that work
    /// on every platform.
    pub secondary: bool,
}

/// The modifiers a [`KeyChord`] can name.
pub const KEY_MODIFIERS: &[&str] = &["ctrl", "alt", "shift", "cmd", "secondary"];

/// Keys with a name rather than a character.
pub const KEY_NAMES: &[&str] = &[
    "up",
    "down",
    "left",
    "right",
    "escape",
    "tab",
    "enter",
    "backspace",
    "delete",
    "insert",
    "home",
    "end",
    "pageup",
    "pagedown",
    "space",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

impl KeyChord {
    /// Reads `ctrl-shift-n`: modifiers, each at most once, then the key.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut chord = Self {
            key: String::new(),
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
            secondary: false,
        };
        // A trailing `-` after a separator is the minus key (`ctrl--`).
        let (modifiers, key) = match text.strip_suffix("--") {
            Some(rest) => (Some(rest), "-"),
            None => match text.rsplit_once('-') {
                Some((modifiers, key)) if !modifiers.is_empty() => (Some(modifiers), key),
                _ => (None, text),
            },
        };
        for modifier in modifiers
            .into_iter()
            .flat_map(|modifiers| modifiers.split('-'))
        {
            let held = match modifier {
                "ctrl" => &mut chord.ctrl,
                "alt" => &mut chord.alt,
                "shift" => &mut chord.shift,
                "cmd" => &mut chord.cmd,
                "secondary" => &mut chord.secondary,
                _ => {
                    return Err(format!(
                        "unknown modifier `{modifier}`; use {}",
                        KEY_MODIFIERS.join(", ")
                    ));
                },
            };
            if *held {
                return Err(format!("`{modifier}` twice"));
            }
            *held = true;
        }
        let mut chars = key.chars();
        let character = match (chars.next(), chars.next()) {
            (Some(c), None) => c.is_ascii_graphic() && !c.is_ascii_uppercase(),
            _ => false,
        };
        if !character && !KEY_NAMES.contains(&key) {
            return Err(format!(
                "unknown key `{key}`; use a lowercase letter, digit or mark, or one of {}",
                KEY_NAMES.join(", ")
            ));
        }
        chord.key = key.to_owned();
        Ok(chord)
    }
}
