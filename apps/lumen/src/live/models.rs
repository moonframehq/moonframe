//! The selected ID is captured with each submitted turn. Searching or
//! cancelling never modifies the draft, conversation or in-flight request.
use {
    super::{Chat, Request, SyncSender},
    ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    unicode_segmentation::UnicodeSegmentation,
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
    pub selected: usize,
    matches: Vec<usize>,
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
        match text {
            Some(s)
                if !s.is_empty()
                    && s.len() + picker.query.len() <= 160
                    && !s.contains(char::is_control) =>
            {
                picker.query.push_str(s)
            },
            None => {
                let Some((idx, _)) = picker.query.grapheme_indices(true).next_back() else {
                    return false;
                };
                picker.query.truncate(idx);
            },
            _ => return false,
        }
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
            Down | Tab if picker.selected + 1 < picker.matches.len() => picker.selected += 1,
            Up | BackTab if picker.selected > 0 => picker.selected -= 1,
            Backspace => return self.models.edit(None),
            Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.models.edit(Some(ch.encode_utf8(&mut [0; 4])));
            },
            _ => return false,
        }
        true
    }
}
