//! Sections an agent keeps beside live chat. The worker validates and wraps
//! them, so the UI thread only stores finished rows. Agents send content and
//! never colors, positions or escape codes.
use {
    ratatui::crossterm::event::KeyCode,
    serde::Deserialize,
    serde_json::{Value, json},
    unicode_segmentation::UnicodeSegmentation,
    unicode_width::UnicodeWidthStr,
};

#[cfg(test)]
mod tests;

pub(super) const TOOL: &str = "panel";
pub(super) const WIDTH: u16 = 32;
/// Narrower terminals open the pane over the chat instead of beside it.
const BESIDE: u16 = 92;
/// Text cells inside the pane, in the theme with the widest frame.
const CELLS: usize = 25;
const MAX_SECTIONS: usize = 8;
const MAX_ROWS: usize = 24;
const MAX_TEXT: usize = 200;

pub(super) fn schema() -> Value {
    json!({"type":"function","function":{
        "name": TOOL,
        "description": "Set one section of the side pane the user sees beside the chat. Use it for a plan, progress or findings during longer work, never for the answer itself. Sending an id again replaces that section. Empty rows remove it.",
        "parameters": {"type":"object","properties":{
            "id": {"type":"string"},
            "title": {"type":"string"},
            "rows": {"type":"array","description":"Up to 24 short rows","items":{"type":"object","properties":{
                "kind": {"type":"string","enum":["text","check","item","alert","field","progress"]},
                "text": {"type":"string"},
                "detail": {"type":"string","description":"Second line of an item or alert, or value of a field"},
                "state": {"type":"string","enum":["todo","doing","done"],"description":"For check"},
                "done": {"type":"integer","description":"For progress"},
                "total": {"type":"integer","description":"For progress"}
            },"required":["kind"],"additionalProperties":false}}
        },"required":["id","title","rows"],"additionalProperties":false}
    }})
}

#[derive(Deserialize)]
struct Input {
    id: String,
    title: Option<String>,
    rows: Option<Vec<InputRow>>,
}

#[derive(Deserialize)]
struct InputRow {
    kind: Kind,
    // Strict providers send null for every optional field.
    text: Option<String>,
    detail: Option<String>,
    state: Option<State>,
    done: Option<u64>,
    total: Option<u64>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    // keep-sorted start
    Alert,
    Check,
    Field,
    Item,
    Progress,
    Text,
    // keep-sorted end
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum State {
    // keep-sorted start
    Doing,
    Done,
    Todo,
    // keep-sorted end
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mark {
    // keep-sorted start
    Alert,
    Doing,
    Done,
    Item,
    Todo,
    // keep-sorted end
}

#[derive(Debug, PartialEq)]
pub(super) enum Row {
    // keep-sorted start
    Bar(u16),
    Blank,
    Field {
        label: String,
        value: String,
    },
    Heading {
        title: String,
        side: String,
    },
    Line {
        mark: Option<Mark>,
        indent: u16,
        text: String,
        dim: bool,
    },
    // keep-sorted end
}

#[derive(Debug, PartialEq)]
pub(super) struct Section {
    id: String,
    rows: Vec<Row>,
}

impl Section {
    /// The error text goes back to the model so it can correct the call.
    pub fn parse(args: &Value) -> Result<Self, String> {
        let input = Input::deserialize(args).map_err(|err| err.to_string())?;
        let id = tidy(&input.id);
        if id.is_empty() {
            return Err("id is empty".into());
        }
        let source = input.rows.unwrap_or_default();
        if source.is_empty() {
            return Ok(Self { id, rows: vec![] });
        }
        if source.len() > MAX_ROWS {
            return Err(format!("at most {MAX_ROWS} rows per section"));
        }
        let side = summary(&source);
        let mut title = tidy(input.title.as_deref().unwrap_or_default());
        if title.is_empty() {
            title.clone_from(&id);
        }
        let mut rows = vec![Row::Heading {
            title: fit(&title, CELLS - side.width() - 1),
            side,
        }];
        for row in source {
            row.render(&mut rows)?;
        }
        Ok(Self { id, rows })
    }
}

/// Count what the section holds, so the model never has to keep totals right.
fn summary(rows: &[InputRow]) -> String {
    let count = |kind| rows.iter().filter(|row| row.kind == kind).count();
    let checks = count(Kind::Check);
    if checks > 0 {
        let done = rows
            .iter()
            .filter(|row| row.kind == Kind::Check && row.state == Some(State::Done))
            .count();
        return format!("{done} of {checks}");
    }
    if let [
        InputRow {
            kind: Kind::Progress,
            done: Some(done),
            total: Some(total),
            ..
        },
    ] = rows
        && *total <= 99_999
    {
        return format!("{} of {total}", done.min(total));
    }
    match count(Kind::Alert) + count(Kind::Item) {
        0 => String::new(),
        items => items.to_string(),
    }
}

impl InputRow {
    fn render(self, rows: &mut Vec<Row>) -> Result<(), String> {
        let text = tidy(self.text.as_deref().unwrap_or_default());
        let detail = tidy(self.detail.as_deref().unwrap_or_default());
        if self.kind != Kind::Progress && text.is_empty() {
            return Err("only progress rows can leave out text".into());
        }
        match self.kind {
            Kind::Text => lines(rows, None, 0, &text, false),
            Kind::Check => {
                let mark = match self.state.unwrap_or(State::Todo) {
                    State::Doing => Mark::Doing,
                    State::Done => Mark::Done,
                    State::Todo => Mark::Todo,
                };
                lines(rows, Some(mark), 2, &text, mark == Mark::Done);
            },
            Kind::Alert | Kind::Item => {
                let mark = if self.kind == Kind::Alert {
                    Mark::Alert
                } else {
                    Mark::Item
                };
                lines(rows, Some(mark), 2, &text, false);
                lines(rows, None, 2, &detail, true);
            },
            Kind::Field if text.width() + detail.width() < CELLS => rows.push(Row::Field {
                label: text,
                value: detail,
            }),
            Kind::Field => {
                lines(rows, None, 0, &text, true);
                lines(rows, None, 2, &detail, false);
            },
            Kind::Progress => {
                let (Some(done), Some(total @ 1..)) = (self.done, self.total) else {
                    return Err("progress needs done and a total above 0".into());
                };
                lines(rows, None, 0, &text, true);
                let percent = u128::from(done.min(total)) * 100 / u128::from(total);
                rows.push(Row::Bar(percent as u16));
            },
        }
        Ok(())
    }
}

/// One line of printable text, cut at a length no row should need.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|ch| !ch.is_control()));
        if out.len() > MAX_TEXT * 4 {
            break;
        }
    }
    fit(out.trim(), MAX_TEXT)
}

fn fit(text: &str, cells: usize) -> String {
    if text.width() <= cells {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 1;
    for glyph in text.graphemes(true) {
        used += glyph.width();
        if used > cells {
            break;
        }
        out.push_str(glyph);
    }
    out.push('…');
    out
}

fn lines(rows: &mut Vec<Row>, mark: Option<Mark>, indent: u16, text: &str, dim: bool) {
    for (i, text) in wrap(text, CELLS - usize::from(indent))
        .into_iter()
        .enumerate()
    {
        rows.push(Row::Line {
            mark: mark.filter(|_| i == 0),
            indent,
            text,
            dim,
        });
    }
}

/// Break at spaces, and inside a word only when it is wider than a line.
fn wrap(text: &str, cells: usize) -> Vec<String> {
    let mut out = vec![];
    let mut line = String::new();
    let mut used = 0;
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let width = word.width();
        if used > 0 && used + 1 + width <= cells {
            line.push(' ');
            line.push_str(word);
            used += 1 + width;
            continue;
        }
        if used > 0 {
            out.push(std::mem::take(&mut line));
            used = 0;
        }
        for glyph in word.graphemes(true) {
            if used + glyph.width() > cells {
                out.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(glyph);
            used += glyph.width();
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    // keep-sorted start
    Beside,
    Hidden,
    Over,
    // keep-sorted end
}

#[derive(Default)]
pub(super) struct Pane {
    sections: Vec<Section>,
    hidden: bool,
    over: bool,
    scroll: usize,
}

impl Pane {
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    pub fn place(&self, columns: u16) -> Place {
        match (self.is_empty(), columns >= BESIDE) {
            (false, true) if !self.hidden => Place::Beside,
            (false, false) if self.over => Place::Over,
            _ => Place::Hidden,
        }
    }

    /// Columns left for the chat. An open overlay covers it without reflowing.
    pub fn chat_width(&self, columns: u16) -> u16 {
        match self.place(columns) {
            Place::Beside => columns - WIDTH,
            _ => columns,
        }
    }

    /// The overlay stops above the composer so the draft stays readable.
    pub fn height(&self, (columns, height): (u16, u16)) -> u16 {
        match self.place(columns) {
            Place::Over => height.saturating_sub(5),
            _ => height,
        }
    }

    /// Rows of content that fit between the top margin and the footer.
    pub fn page(&self, size: (u16, u16)) -> usize {
        self.height(size).saturating_sub(5).into()
    }

    fn len(&self) -> usize {
        let rows: usize = self.sections.iter().map(|s| s.rows.len() + 1).sum();
        rows.saturating_sub(1)
    }

    pub fn overflows(&self, size: (u16, u16)) -> bool {
        self.len() > self.page(size)
    }

    pub fn visible(&self, size: (u16, u16)) -> impl Iterator<Item = &Row> {
        self.sections
            .iter()
            .enumerate()
            .flat_map(|(i, section)| {
                (i > 0)
                    .then_some(&Row::Blank)
                    .into_iter()
                    .chain(&section.rows)
            })
            .skip(self.scroll)
            .take(self.page(size))
    }

    /// Returns whether a frame is needed, counting the hint that a hidden
    /// pane has content.
    pub fn set(&mut self, section: Section, size: (u16, u16)) -> bool {
        let (place, empty) = (self.place(size.0), self.is_empty());
        let found = self.sections.iter().position(|s| s.id == section.id);
        match found {
            Some(i) if self.sections[i] == section => return false,
            Some(i) if section.rows.is_empty() => {
                self.sections.remove(i);
            },
            Some(i) => self.sections[i] = section,
            None if section.rows.is_empty() => return false,
            None => {
                if self.sections.len() == MAX_SECTIONS {
                    self.sections.remove(0);
                }
                self.sections.push(section);
            },
        }
        if self.is_empty() {
            self.over = false;
            self.scroll = 0;
        }
        self.clamp(size);
        place != Place::Hidden || empty != self.is_empty()
    }

    pub fn clamp(&mut self, size: (u16, u16)) {
        // A hidden overlay has no viewport. Clamping to the full height
        // here would move the reader up by the height of the composer.
        if self.place(size.0) != Place::Hidden {
            self.scroll = self.scroll.min(self.len().saturating_sub(self.page(size)));
        }
    }

    pub fn toggle(&mut self, size: (u16, u16)) -> bool {
        if self.is_empty() {
            return false;
        }
        if size.0 >= BESIDE {
            self.hidden = !self.hidden;
            self.over = false;
        } else {
            self.over = !self.over;
        }
        self.clamp(size);
        true
    }

    pub fn navigate(&mut self, code: KeyCode, size: (u16, u16)) -> bool {
        if self.place(size.0) == Place::Hidden {
            return false;
        }
        let before = self.scroll;
        self.scroll = match code {
            KeyCode::Down => before + 1,
            KeyCode::Up => before.saturating_sub(1),
            KeyCode::PageDown => before + self.page(size),
            KeyCode::PageUp => before.saturating_sub(self.page(size)),
            KeyCode::Home => 0,
            KeyCode::End => self.len(),
            _ => return false,
        };
        self.clamp(size);
        before != self.scroll
    }
}
