//! The selected ID is captured with each submitted turn. Searching or
//! cancelling never modifies the draft, conversation or in-flight request.
use {
    super::{Arc, Chat, Request, SyncSender, editor::Cursor},
    ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
};

#[cfg(test)]
mod tests;

pub(crate) fn model_query(draft: &str) -> Option<&str> {
    let draft = draft.trim();
    let (cmd, query) = draft.split_once(char::is_whitespace).unwrap_or((draft, ""));
    cmd.eq_ignore_ascii_case("/model").then_some(query.trim())
}

#[derive(Default)]
pub(crate) struct Picker {
    pub query: String,
    cursor: Cursor,
    pub warning: Option<&'static str>,
    pub selected: usize,
    matches: Vec<usize>,
}

impl Picker {
    pub fn cursor(&self) -> usize {
        self.cursor.at(&self.query)
    }

    fn navigate(&mut self, key: KeyCode, page: usize) -> Option<bool> {
        use KeyCode::*;
        let last = self.matches.len().saturating_sub(1);
        let next = match key {
            Down | Tab => (self.selected + 1).min(last),
            Up | BackTab => self.selected.saturating_sub(1),
            PageDown => (self.selected + page).min(last),
            PageUp => self.selected.saturating_sub(page),
            Home if self.query.is_empty() => 0,
            End if self.query.is_empty() => last,
            _ => return None,
        };
        Some(std::mem::replace(&mut self.selected, next) != next)
    }
}

pub(crate) struct Models {
    selection: Selection,
    list: Vec<String>,
    status: Status,
    pub picker: Option<Picker>,
}

// Only initial Codex discovery may pick a default on the user's behalf.
// A custom API model need not be advertised by the discovery endpoint.
enum Selection {
    // keep-sorted start
    Api(Arc<str>),
    Codex(Arc<str>),
    Discovering,
    Removed,
    // keep-sorted end
}

impl Selection {
    fn id(&self) -> Option<&Arc<str>> {
        match self {
            Self::Api(id) | Self::Codex(id) => Some(id),
            Self::Discovering | Self::Removed => None,
        }
    }

    fn refresh(&mut self, ids: &[String]) {
        match self {
            Self::Discovering if !ids.is_empty() => *self = Self::Codex(Arc::from(ids[0].as_str())),
            Self::Codex(id) if !ids.iter().any(|new| new == id.as_ref()) => *self = Self::Removed,
            _ => {},
        }
    }

    fn choose(&mut self, id: &str) {
        *self = match self {
            Self::Api(_) => Self::Api(Arc::from(id)),
            _ => Self::Codex(Arc::from(id)),
        };
    }
}

enum Status {
    // keep-sorted start
    Failed(&'static str),
    Loaded,
    Loading,
    Unloaded,
    // keep-sorted end
}

impl Models {
    pub(super) fn new(current: Option<String>) -> Self {
        Self {
            selection: match current {
                Some(id) => Selection::Api(Arc::from(id)),
                None => Selection::Discovering,
            },
            list: vec![],
            status: Status::Unloaded,
            picker: None,
        }
    }

    /// Reserve space for the frame, filter and shortcuts. Input and
    /// rendering must agree on a page even after a terminal resize.
    pub fn page_size(&self, height: u16) -> usize {
        self.list
            .len()
            .clamp(3, 8)
            .min(usize::from(height.saturating_sub(9).max(1)))
    }

    pub fn needs_selection(&self) -> bool {
        matches!(self.selection, Selection::Removed)
    }

    pub fn loading(&self) -> bool {
        matches!(self.status, Status::Loading)
    }

    pub(super) fn for_turn(&self) -> Option<Arc<str>> {
        self.selection.id().cloned()
    }

    pub fn current(&self) -> Option<&str> {
        self.selection.id().map(AsRef::as_ref)
    }

    pub fn message(&self) -> Option<&'static str> {
        match self.status {
            Status::Failed(reason) => Some(reason),
            Status::Loading => Some("Loading models…"),
            Status::Unloaded => Some("Connecting…"),
            Status::Loaded => None,
        }
    }

    pub fn filtered(&self) -> impl ExactSizeIterator<Item = &str> {
        let indices = self
            .picker
            .as_ref()
            .map_or(&[][..], |picker| picker.matches.as_slice());
        indices.iter().map(|&i| self.list[i].as_str())
    }

    pub(super) fn load(&mut self, tx: &SyncSender<Request>) {
        if matches!(self.status, Status::Loading) {
            return;
        }
        self.status = match tx.try_send(Request::Models) {
            Ok(()) => Status::Loading,
            Err(_) => Status::Failed("Model worker unavailable"),
        };
    }

    pub(super) fn received(&mut self, result: Result<Vec<String>, &'static str>) {
        // A refresh can reorder the catalog while the user is choosing.
        // Keep focus by ID, independently of the checked (active) model.
        let focused = self
            .picker
            .as_ref()
            .and_then(|p| p.matches.get(p.selected))
            .map(|&i| self.list[i].clone());
        match result {
            Ok(ids) => {
                self.selection.refresh(&ids);
                self.status = if ids.is_empty() {
                    Status::Failed("No models available")
                } else {
                    Status::Loaded
                };
                self.list = ids;
            },
            Err(reason) => self.status = Status::Failed(reason),
        }
        self.filter();
        if let (Some(id), Some(picker)) = (focused, &mut self.picker)
            && let Some(index) = picker.matches.iter().position(|&i| self.list[i] == id)
        {
            picker.selected = index;
        }
    }

    fn filter(&mut self) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let current = self.selection.id().map(AsRef::as_ref);
        picker.matches.clear();
        let query = picker.query.trim();
        let folded = query.to_ascii_lowercase();
        let mut exact = None;
        let mut fallback = None;
        for (i, id) in self.list.iter().enumerate() {
            if !query.is_empty() && !id.to_ascii_lowercase().contains(&folded) {
                continue;
            }
            // Model IDs are case-sensitive even though filtering is not.
            if id == query || (query.is_empty() && current == Some(id.as_str())) {
                exact = Some(picker.matches.len());
            } else if id.eq_ignore_ascii_case(query) {
                fallback.get_or_insert(picker.matches.len());
            }
            picker.matches.push(i);
        }
        picker.selected = exact.or(fallback).unwrap_or_default();
    }

    pub fn edit(&mut self, text: Option<&str>) -> bool {
        let Some(picker) = &mut self.picker else {
            return false;
        };
        if let Some(s) = text {
            let warning = if s.contains(char::is_control) {
                Some("Single line only")
            } else if s.len() + picker.query.len() > 160 {
                Some("Filter exceeds 160 bytes")
            } else {
                None
            };
            if let Some(warning) = warning {
                return picker.warning.replace(warning) != Some(warning);
            }
        }
        if !picker.cursor.edit(&mut picker.query, text)
            && !(text.is_none() && picker.warning.is_some())
        {
            return false;
        }
        picker.warning = None;
        self.filter();
        true
    }

    fn edit_key(&mut self, key: KeyEvent) -> bool {
        let Some(picker) = &mut self.picker else {
            return false;
        };
        let len = picker.query.len();
        let Some(changed) = picker.cursor.key(&mut picker.query, key) else {
            return false;
        };
        let clear = key.code == KeyCode::Char('u') && key.modifiers.contains(KeyModifiers::CONTROL);
        if len == picker.query.len() && !(clear && picker.warning.is_some()) {
            return changed;
        }
        picker.warning = None;
        self.filter();
        true
    }
}

impl Chat {
    pub fn open_models(&mut self, query: &str) {
        self.models.picker = Some(Picker::default());
        if !self.models.edit(Some(query)) {
            self.models.filter();
        }
        if matches!(self.models.status, Status::Unloaded | Status::Failed(_)) {
            self.models.load(&self.requests);
        }
    }

    pub fn refresh_models(&mut self) {
        let cached = matches!(self.models.status, Status::Loaded);
        self.open_models("");
        if cached {
            self.models.load(&self.requests);
        }
    }

    pub fn model_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        let page = self.models.page_size(self.size.1);
        let Some(picker) = &mut self.models.picker else {
            return false;
        };
        if matches!(self.models.status, Status::Loaded)
            && picker.warning.is_none()
            && let Some(changed) = picker.navigate(key.code, page)
        {
            return changed;
        }
        match key.code {
            Esc => self.models.picker = None,
            Enter if picker.warning.is_some() => return false,
            F(5) | Enter if matches!(self.models.status, Status::Failed(_)) => {
                self.models.load(&self.requests)
            },
            F(5) if !matches!(self.models.status, Status::Loading) => {
                self.models.load(&self.requests)
            },
            Enter if matches!(self.models.status, Status::Loaded) => {
                let Some(&i) = picker.matches.get(picker.selected) else {
                    return false;
                };
                self.models.selection.choose(&self.models.list[i]);
                self.models.picker = None;
            },
            Backspace => return self.models.edit(None),
            Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.models.edit(Some(ch.encode_utf8(&mut [0; 4])));
            },
            _ => return self.models.edit_key(key),
        }
        true
    }
}
