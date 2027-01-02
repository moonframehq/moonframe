//! Interactive, offline design preview. Never reads provider config or runs tools.
use std::io;

use ratatui::crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
};
use unicode_segmentation::UnicodeSegmentation;

use catalog::{Item, Menu};

// keep-sorted start
mod catalog;
mod panels;
mod preferences;
#[cfg(test)]
mod tests;
mod view;
// keep-sorted end

#[derive(Default)]
struct Preview {
    state: panels::State,
    tools_expanded: bool,
    first_run: bool,
    initial_layout_missing: bool,
    layout_changed: bool,
    menu: Option<Menu>,
    query: String,
    selected: usize,
    login_step: Option<&'static Item>,
    model: usize,
    draft: String,
    notice: &'static str,
}

impl Preview {
    fn restore_layout(&mut self, index: Option<usize>, interacted: bool) -> bool {
        self.initial_layout_missing = index.is_none();
        if self.layout_changed {
            return false;
        }
        self.first_run = index.is_none() && !interacted;
        let next = index.unwrap_or_default();
        let redraw = next != self.state.theme || self.first_run;
        self.state.theme = next;
        redraw
    }

    fn show(&mut self, menu: Option<Menu>) {
        if menu == Some(Menu::Compact) && self.state.compact() {
            self.show(None);
            self.notice = "Already summarized · 10k tokens";
            return;
        }
        self.menu = menu;
        self.login_step = None;
        self.query.clear();
        self.selected = match menu {
            Some(Menu::Model) => self.model,
            Some(Menu::Theme) => self.state.theme,
            Some(Menu::Resume) => self.state.session,
            _ => 0,
        };
        self.notice = "";
    }

    fn matches(&self) -> impl Iterator<Item = (usize, &'static Item)> {
        let query = self.query.to_lowercase();
        self.menu
            .into_iter()
            .flat_map(Menu::entries)
            .enumerate()
            .filter(move |(_, item)| {
                query.is_empty()
                    || [item.name, item.source, item.detail]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query))
            })
    }

    fn choose(&mut self) {
        let Some(menu) = self.menu else {
            self.notice = "Offline preview · no message sent";
            return;
        };
        let Some((index, item)) = self.matches().nth(self.selected) else {
            return;
        };
        if let Some(next) = item.next {
            self.show(Some(next));
            return;
        }
        match menu {
            Menu::Commands => unreachable!("commands open menus"),
            Menu::Api | Menu::Login => self.login_step = Some(item),
            Menu::Model => {
                self.model = index;
                self.show(None);
            },
            Menu::Skills | Menu::Files => {
                self.show(None);
                if !self.draft.is_empty() && !self.draft.ends_with(char::is_whitespace) {
                    self.edit(Some(" "));
                }
                let prefix = if menu == Menu::Files {
                    "@"
                } else {
                    "$"
                };
                self.edit(Some(&format!("{prefix}{} ", item.name)));
            },

            Menu::Theme => {
                self.layout_changed = true;
                self.state.theme = index;
                self.show(None);
            },
            Menu::Resume => {
                self.state.session = index;
                self.show(None);
            },
            Menu::Compact => {
                self.show(None);
                if index == 1 && !self.state.compact() {
                    self.state.summarize();
                    self.notice = "Summarized · saved 18k tokens";
                }
            },
            Menu::Jobs | Menu::Mcp | Menu::Permissions => self.state.activate(menu, index, item),
            Menu::Usage | Menu::Context => self.show(None),
            Menu::Approval => {
                self.show(None);
                self.notice = if index == 0 {
                    "Denied · demo only"
                } else {
                    "Allowed once · nothing executed"
                };
            },
        }
    }

    fn edit(&mut self, text: Option<&str>) {
        if self.login_step.is_some() || self.menu.is_some_and(|menu| !menu.searchable()) {
            return;
        }
        self.first_run = false;
        self.notice = "";
        let field = if self.menu.is_some() {
            self.selected = 0;
            &mut self.query
        } else {
            &mut self.draft
        };
        if let Some(text) = text {
            field.extend(
                text.chars()
                    .filter(|ch| !ch.is_control())
                    .take(2048usize.saturating_sub(field.chars().count())),
            );
        } else if let Some((idx, _)) = field.grapheme_indices(true).next_back() {
            field.truncate(idx);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        use KeyCode::{BackTab, Backspace, Char, Down, Enter, Esc, Tab, Up};
        self.first_run = false;
        if self.menu == Some(Menu::Theme) {
            match key.code {
                KeyCode::Left | Up | BackTab => {
                    self.selected =
                        (self.selected + catalog::THEMES.len() - 1) % catalog::THEMES.len();
                    return;
                },
                KeyCode::Right | Down | Tab | KeyCode::F(2) => {
                    self.selected = (self.selected + 1) % catalog::THEMES.len();
                    return;
                },
                _ => {},
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let menu = match key.code {
                Char('o')
                    if self.menu.is_none() && catalog::THEMES[self.state.theme].name == "Bare" =>
                {
                    self.tools_expanded = !self.tools_expanded;
                    return;
                },
                Char('p') => Menu::Commands,
                Char('r') => Menu::Resume,
                Char('k') => Menu::Model,
                Char('l') => Menu::Login,
                Char('s') => Menu::Skills,
                _ => return,
            };
            self.show(Some(menu));
            return;
        }
        if self.login_step.is_some() {
            if key.code == Esc {
                self.login_step = None;
            }
            return;
        }
        match key.code {
            Esc if self.menu == Some(Menu::Api) => {
                self.show(Some(Menu::Login));
                self.selected = Menu::Login
                    .entries()
                    .iter()
                    .position(|entry| entry.next == Some(Menu::Api))
                    .unwrap_or_default();
            },
            Esc => self.show(None),
            Enter => self.choose(),
            Char('/') if self.menu.is_none() && self.draft.is_empty() => {
                self.show(Some(Menu::Commands))
            },
            KeyCode::F(2) => {
                self.layout_changed = true;
                self.state.theme = (self.state.theme + 1) % catalog::THEMES.len();
                self.show(None);
            },
            Char('@' | '$')
                if self.menu.is_none()
                    && (self.draft.is_empty() || self.draft.ends_with(char::is_whitespace)) =>
            {
                self.show(Some(if key.code == Char('@') {
                    Menu::Files
                } else {
                    Menu::Skills
                }));
            },
            Char(ch) => self.edit(Some(ch.encode_utf8(&mut [0; 4]))),
            Backspace if self.menu == Some(Menu::Commands) && self.query.is_empty() => {
                self.show(None)
            },
            Backspace => self.edit(None),
            Up | BackTab => self.selected = self.selected.saturating_sub(1),
            Down | Tab => {
                self.selected = (self.selected + 1).min(self.matches().count().saturating_sub(1))
            },
            _ => {},
        }
    }
}

enum Message {
    Input(io::Result<Event>),
    Layout(Option<usize>),
}

fn main() -> io::Result<()> {
    use std::{sync::mpsc, thread};
    let (tx, rx) = mpsc::sync_channel(16);
    let (save, changes) = mpsc::channel();
    let loaded = tx.clone();
    let settings = thread::spawn(move || -> io::Result<()> {
        let Some(path) = preferences::path() else {
            let _ = loaded.send(Message::Layout(None));
            return Ok(());
        };
        let initial = preferences::load(&path);
        let _ = loaded.send(Message::Layout(initial.as_ref().ok().copied().flatten()));
        drop(loaded);
        let initial = initial?;
        if let Ok(index) = changes.recv()
            && initial != Some(index)
        {
            preferences::save(&path, index)?;
        }
        Ok(())
    });
    let mut preview = Preview::default();
    let result = ratatui::run(|terminal| {
        execute!(io::stdout(), EnableBracketedPaste)?;
        // Reuse preferences already available before the first frame without
        // waiting on a slow home directory. The input producer starts below.
        if let Ok(Message::Layout(index)) = rx.try_recv() {
            preview.restore_layout(index, false);
        }
        thread::spawn(move || {
            loop {
                let input = event::read();
                let stop = match &input {
                    Ok(Event::Key(key)) => quit(*key),
                    Err(_) => true,
                    _ => false,
                };
                if tx.send(Message::Input(input)).is_err() || stop {
                    break;
                }
            }
        });
        let result = run(terminal, &mut preview, rx);
        execute!(io::stdout(), DisableBracketedPaste)?;
        result
    });
    if result.is_ok() && (preview.layout_changed || preview.initial_layout_missing) {
        let _ = save.send(preview.state.theme);
    }
    drop(save);
    // The terminal has already been restored. Never wait on disk while drawing.
    if let Ok(Err(err)) = settings.join() {
        eprintln!("Layout preference unavailable · {err}");
    }
    result
}

fn quit(key: KeyEvent) -> bool {
    key.kind != KeyEventKind::Release
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('c' | 'q'))
}

fn run(
    terminal: &mut ratatui::DefaultTerminal,
    preview: &mut Preview,
    rx: std::sync::mpsc::Receiver<Message>,
) -> io::Result<()> {
    let mut interacted = false;
    terminal.draw(|frame| view::draw(frame, preview))?;
    for message in rx {
        match message {
            Message::Layout(index) => {
                if !preview.restore_layout(index, interacted) {
                    continue;
                }
            },
            Message::Input(input) => match input? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if quit(key) {
                        break;
                    }
                    interacted = true;
                    preview.key(key);
                },
                Event::Paste(text) if preview.menu.is_none() => {
                    interacted = true;
                    preview.edit(Some(&text));
                },
                Event::Resize(..) => {},
                _ => continue,
            },
        }
        terminal.draw(|frame| view::draw(frame, preview))?;
    }
    Ok(())
}
