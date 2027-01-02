//! Completion for the slash commands live chat supports. A draft that matches
//! none of them, such as a path, is an ordinary message.
use {
    super::Chat,
    crate::{
        Preview,
        catalog::{QUIT_KEYS, THEMES},
    },
    ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
};

#[cfg(test)]
mod tests;

const THEME: &str = "/theme ";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    // keep-sorted start
    Model,
    Pane,
    Quit,
    Theme(usize),
    Themes,
    // keep-sorted end
}

pub(crate) struct Choice {
    pub name: &'static str,
    pub detail: &'static str,
    pub key: &'static str,
    action: Action,
}

const COMMANDS: &[Choice] = &[
    choice("/model", "Choose a model", "Ctrl+K", Action::Model),
    choice("/theme", "Change the theme", "F2", Action::Themes),
    choice("/pane", "Show or hide the side pane", "F3", Action::Pane),
    choice("/quit", "Close Lumen", QUIT_KEYS, Action::Quit),
    choice("/exit", "Close Lumen", QUIT_KEYS, Action::Quit),
];

const fn choice(
    name: &'static str,
    detail: &'static str,
    key: &'static str,
    action: Action,
) -> Choice {
    Choice {
        name,
        detail,
        key,
        action,
    }
}

/// Reset on every edit, so typing reopens a closed menu.
#[derive(Default)]
pub(crate) struct Completion {
    pub selected: usize,
    closed: bool,
}

/// Case-insensitive, and safe for a prefix that ends inside a character.
fn starts(name: &str, prefix: &str) -> bool {
    name.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

impl Chat {
    /// The open menu's rows. Empty when there is no menu.
    pub fn choices(&self, draft: &str) -> Vec<Choice> {
        if self.completion.closed
            || self.notice.is_some()
            || self.models.picker.is_some()
            || !draft.starts_with('/')
        {
            return vec![];
        }
        if starts(draft, THEME) {
            let query = draft[THEME.len()..].trim();
            return THEMES
                .iter()
                .enumerate()
                .filter(|(_, theme)| starts(theme.name, query))
                .map(|(i, theme)| choice(theme.name, theme.source, theme.detail, Action::Theme(i)))
                .collect();
        }
        COMMANDS
            .iter()
            .filter(|command| starts(command.name, draft))
            .filter(|command| command.action != Action::Pane || !self.pane.is_empty())
            .map(|c| choice(c.name, c.detail, c.key, c.action))
            .collect()
    }
}

impl Preview {
    /// What Enter would run from the open menu.
    pub(crate) fn command(&self) -> Option<Action> {
        let chat = self.live.as_ref()?;
        let choices = chat.choices(&self.draft);
        Some(choices.get(chat.completion.selected)?.action)
    }

    /// Handle a key the open menu owns, and say whether to redraw.
    pub(crate) fn command_key(&mut self, key: KeyEvent) -> Option<bool> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return None;
        }
        let action = self.command()?;
        let chat = self.live.as_mut()?;
        let choices = chat.choices(&self.draft);
        let (count, selected) = (choices.len(), chat.completion.selected);
        match key.code {
            KeyCode::Up | KeyCode::BackTab => {
                chat.completion.selected = (selected + count - 1) % count;
            },
            KeyCode::Down => chat.completion.selected = (selected + 1) % count,
            KeyCode::Esc => chat.completion.closed = true,
            KeyCode::Tab => {
                let name = choices[selected].name;
                self.fill(match action {
                    Action::Theme(_) => format!("{THEME}{name}"),
                    Action::Themes => THEME.into(),
                    _ => name.into(),
                });
            },
            KeyCode::Enter => match action {
                Action::Model => {
                    self.draft.clear();
                    chat.open_models("");
                },
                Action::Pane => {
                    self.draft.clear();
                    chat.toggle_pane();
                },
                Action::Quit => return None, // The event loop closes the chat.
                Action::Theme(index) => {
                    self.draft.clear();
                    self.layout_changed = true;
                    self.state.theme = index;
                },
                Action::Themes => self.fill(THEME.into()),
            },
            _ => return None,
        }
        Some(count > 1 || !matches!(key.code, KeyCode::Up | KeyCode::Down | KeyCode::BackTab))
    }

    fn fill(&mut self, draft: String) {
        self.draft = draft;
        if let Some(chat) = &mut self.live {
            chat.completion = Completion::default();
        }
    }
}
