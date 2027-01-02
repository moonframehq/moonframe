//! The selected ID is captured with each submitted turn. Searching or
//! cancelling never modifies the draft, conversation or in-flight request.
use {
    super::{Chat, Request, SyncSender, editor::Cursor},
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
}

pub(crate) struct Models {
    current: Option<String>,
    list: Vec<String>,
    status: Status,
    pub picker: Option<Picker>,
}

enum Status {
    Failed(&'static str),
    Loaded,
    Loading,
    Unloaded,
}

impl Models {
    pub(super) fn new(current: Option<String>) -> Self {
        Self {
            current,
            list: vec![],
            status: Status::Unloaded,
            picker: None,
        }
    }

    pub fn catalog_len(&self) -> usize {
        self.list.len()
    }

    pub fn loading(&self) -> bool {
        matches!(self.status, Status::Loading)
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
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
            Ok(ids) if !ids.is_empty() => {
                if self.current.is_none() {
                    self.current = Some(ids[0].clone());
                }
                self.list = ids;
                self.status = Status::Loaded;
            },
            Ok(_) => self.status = Status::Failed("No models available"),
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
        picker.matches.clear();
        picker.selected = 0;
        let query = picker.query.trim().to_ascii_lowercase();
        for (i, id) in self.list.iter().enumerate() {
            if !query.is_empty() && !id.to_ascii_lowercase().contains(&query) {
                continue;
            }
            if (query.is_empty() && self.current.as_ref() == Some(id))
                || id.eq_ignore_ascii_case(&query)
            {
                picker.selected = picker.matches.len();
            }
            picker.matches.push(i);
        }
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

    pub fn model_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::*;
        let Some(picker) = &mut self.models.picker else {
            return false;
        };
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
                self.models.current = Some(self.models.list[i].clone());
                self.models.picker = None;
            },
            Down | Tab | Up | BackTab if !matches!(self.models.status, Status::Loaded) => {
                return false;
            },
            Down | Tab if picker.selected + 1 < picker.matches.len() => picker.selected += 1,
            Up | BackTab if picker.selected > 0 => picker.selected -= 1,
            Backspace => return self.models.edit(None),
            Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.models.edit(Some(ch.encode_utf8(&mut [0; 4])));
            },
            _ => return self.models.edit_key(key),
        }
        true
    }
}
