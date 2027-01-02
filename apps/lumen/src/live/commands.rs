//! Completion for the slash commands live chat supports. A draft that matches
//! none of them, such as a path, is an ordinary message.
use {
    super::{Chat, Notice},
    crate::{
        Preview,
        catalog::{QUIT_KEYS, THEMES},
        report,
    },
    ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
};

#[cfg(test)]
mod tests;

const THEME: &str = "/theme ";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    // keep-sorted start
    Help,
    Model,
    Pane,
    Quit,
    Report,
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
    choice("/help", "Keyboard shortcuts", "F1", Action::Help),
    choice(
        report::COMMAND,
        "Report a bug or an idea",
        "",
        Action::Report,
    ),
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

/// Case-insensitive, and safe for a prefix that ends inside a character.
fn starts(name: &str, prefix: &str) -> bool {
    name.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

impl Chat {
    // A command can arrive pasted, with trailing whitespace or without its
    // usual UI (e.g. an empty pane). Keep reserved names out of model input.
    pub(super) fn local_notice(&self, draft: &str) -> Option<Notice> {
        let name = draft.split_whitespace().next()?;
        if !name.starts_with('/') {
            return None;
        }
        if name.eq_ignore_ascii_case("/pane") && self.pane.is_empty() {
            return Some(Notice::NoPane);
        }
        if name.eq_ignore_ascii_case("/theme") {
            return Some(Notice::Command("No match · Esc close"));
        }
        if name.eq_ignore_ascii_case("/logout") {
            return Some(Notice::Command("Quit first · use lm --codex --logout"));
        }
        if name.eq_ignore_ascii_case("/login") {
            return Some(Notice::Command("Quit first · use lm --codex"));
        }
        if COMMANDS
            .iter()
            .any(|cmd| cmd.name.eq_ignore_ascii_case(name))
        {
            return Some(Notice::Command("Check command · F1 for help"));
        }
        crate::catalog::COMMANDS
            .iter()
            .any(|cmd| cmd.name.eq_ignore_ascii_case(name))
            .then_some(Notice::Command("Preview only · F1 for live keys"))
    }

    pub fn command_hint(&self, draft: &str) -> Option<&'static str> {
        if !draft.starts_with('/') {
            return None;
        }
        if draft.trim().eq_ignore_ascii_case("/shortcuts") {
            return Some("Enter for shortcuts · Esc close");
        }
        if report::command(draft).is_some() {
            return Some("Enter to review report · Esc close");
        }
        self.local_notice(draft).map(Notice::message)
    }

    /// The open menu's rows. Empty when there is no menu.
    pub fn choices(&self, draft: &str) -> Vec<Choice> {
        if self.help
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
        // A trailing newline from a paste is harmless on a complete
        // command. Never turn a padded abbreviation into an action.
        let trimmed = draft.trim_end();
        COMMANDS
            .iter()
            .filter(|command| starts(command.name, draft) || command.name.eq_ignore_ascii_case(trimmed))
            // Removing a row during streaming could move the highlight
            // from Help to Quit just as the user presses Enter.
            .map(|c| {
                if c.action == Action::Pane && self.pane.is_empty() {
                    choice(c.name, "No pane yet", "", c.action)
                } else {
                    choice(c.name, c.detail, c.key, c.action)
                }
            })
            .collect()
    }
}

impl Preview {
    /// What Enter would run from the open menu.
    pub(crate) fn command(&self) -> Option<Action> {
        let chat = self.live.as_ref()?;
        let choices = chat.choices(&self.draft);
        Some(choices.get(chat.command_index)?.action)
    }

    pub(crate) fn preview_theme(&self) -> Option<usize> {
        if !starts(&self.draft, THEME) {
            return None;
        }
        match self.command()? {
            Action::Theme(index) => Some(index),
            _ => None,
        }
    }

    /// Handle a key the open menu owns, and say whether to redraw.
    pub(crate) fn command_key(&mut self, key: KeyEvent) -> Option<bool> {
        use KeyCode::*;
        let chat = self.live.as_mut()?;
        if chat.help {
            let close = matches!(key.code, Esc | F(1) | Enter);
            chat.help = !close;
            return Some(close);
        }
        if chat.models.picker.is_some() {
            return None;
        }
        // A shortcut chosen from the unfiltered command menu consumes
        // its slash, just as Enter on the corresponding row would.
        let from_menu = self.draft == "/"
            && chat.notice.is_none()
            && (matches!(key.code, F(1..=3) | F(5))
                || (key.code == Char('k') && key.modifiers.contains(KeyModifiers::CONTROL)));
        if from_menu {
            self.draft.clear();
            chat.cursor = Default::default();
            chat.command_index = 0;
        }
        if key.code == F(3) && chat.pane.is_empty() && self.draft.is_empty() {
            if chat.notice.is_some() || chat.interrupted() {
                return Some(from_menu);
            }
            chat.notice = Some(Notice::NoPane);
            return Some(true);
        }
        if key.code == F(1) {
            chat.help = true;
            return Some(true);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == Char('p') && self.draft.is_empty() {
                chat.notice = None;
                self.fill("/".into());
                return Some(true);
            }
            return None;
        }
        if key.code == Enter
            && chat.notice.is_none()
            && self.draft.trim().eq_ignore_ascii_case("/shortcuts")
        {
            chat.help = true;
            self.fill(String::new());
            return Some(true);
        }
        if key.code == Enter
            && chat.notice.is_none()
            && let Some(words) = report::command(&self.draft).map(str::to_owned)
        {
            self.open_report(&words);
            self.fill(String::new());
            return Some(true);
        }
        // A rejected paste owns the first Esc. Keep Enter blocked until
        // an edit, including when the existing draft is a quit command.
        if key.code == Esc && matches!(chat.notice, Some(Notice::RejectedPaste(_))) {
            chat.notice = (!self.draft.is_empty()).then_some(Notice::EditRequired);
            return Some(true);
        }
        // A typo can leave a local command with no matching row. Esc
        // still dismisses the command before it can cancel a running turn.
        if key.code == Esc
            && ((chat.notice.is_some() && self.draft.is_empty())
                || super::model_query(&self.draft).is_some()
                || chat.local_notice(&self.draft).is_some())
        {
            chat.notice = None;
            self.fill(String::new());
            return Some(true);
        }
        let choices = chat.choices(&self.draft);
        let (count, selected) = (choices.len(), chat.command_index);
        let action = choices.get(selected)?.action;
        if let Action::Theme(index) = action
            && matches!(key.code, Left | Right | F(2))
        {
            let count = THEMES.len();
            let step = if key.code == Left {
                count - 1
            } else {
                1
            };
            self.draft = THEME.into();
            chat.cursor = Default::default();
            chat.command_index = (index + step) % count;
            return Some(true);
        }
        match key.code {
            PageUp | PageDown => return Some(false),
            Up | BackTab => {
                chat.command_index = (selected + count - 1) % count;
                return Some(count > 1);
            },
            Down => {
                chat.command_index = (selected + 1) % count;
                return Some(count > 1);
            },
            Esc => self.fill(String::new()),
            Tab => {
                let name = choices[selected].name;
                self.fill(match action {
                    Action::Theme(_) => format!("{THEME}{name}"),
                    Action::Themes => THEME.into(),
                    _ => name.into(),
                });
            },
            Enter => {
                match action {
                    Action::Help => chat.help = true,
                    Action::Model => chat.open_models(""),
                    Action::Pane => {
                        if !chat.toggle_pane() {
                            chat.notice = Some(Notice::NoPane);
                        }
                    },
                    Action::Report => self.open_report(""),
                    Action::Quit => return None, // The event loop closes the chat.
                    Action::Theme(index) => {
                        self.layout_changed = true;
                        self.state.theme = index;
                    },
                    Action::Themes => {
                        self.fill(THEME.into());
                        return Some(true);
                    },
                }
                self.fill(String::new());
            },
            _ => return None,
        }
        Some(true)
    }

    fn fill(&mut self, draft: String) {
        if let Some(chat) = &mut self.live {
            chat.cursor = Default::default();
            chat.command_index = if draft == THEME {
                self.state.theme
            } else {
                0
            };
        }
        self.draft = draft;
    }
}
