//! Offline preview, explicit Moonkit sessions and scripted benchmark controls.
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
#[cfg(feature = "headless")]
mod backend;
mod catalog;
#[cfg(feature = "fixture")]
mod fixture;
#[cfg(feature = "headless")]
mod headless;
mod history;
#[cfg(feature = "headless")]
mod live;
mod panels;
mod preferences;
#[cfg(test)]
mod tests;
#[cfg(feature = "headless")]
mod tools;
mod view;
// keep-sorted end

#[derive(Default)]
struct Preview {
    #[cfg(feature = "fixture")]
    fixture: Option<fixture::Client>,
    #[cfg(feature = "headless")]
    live: Option<live::Chat>,
    state: panels::State,
    history: history::History,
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
        #[cfg(feature = "fixture")]
        if self.fixture.is_some() {
            return false;
        }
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
    #[cfg(feature = "fixture")]
    Fixture(io::Result<Option<String>>),
    History(u64, io::Result<history::Page>),
    Input(io::Result<Event>),
    Layout(Option<usize>),
    #[cfg(feature = "headless")]
    Live(live::Event),
}

fn main() -> io::Result<()> {
    use std::{sync::mpsc, thread};
    let mut args = std::env::args_os().skip(1).peekable();
    if args
        .peek()
        .is_some_and(|arg| arg == "-p" || arg == "--headless")
    {
        #[cfg(feature = "headless")]
        return headless::run().map_err(io::Error::other);
        #[cfg(not(feature = "headless"))]
        return Err(io::Error::other("rebuild lm with --features headless"));
    }
    #[cfg(feature = "headless")]
    let mut config = None;
    #[cfg(feature = "fixture")]
    let mut port = None;
    let file = match (args.next(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some(flag), _, _) if flag == "--chat" => {
            #[cfg(feature = "headless")]
            {
                config = Some(headless::chat_config().map_err(io::Error::other)?);
                None
            }
            #[cfg(not(feature = "headless"))]
            return Err(io::Error::other("rebuild lm with --features headless"));
        },
        #[cfg(feature = "fixture")]
        (Some(flag), Some(value), None) if flag == "--fixture-port" => {
            port = Some(value.to_string_lossy().parse().map_err(io::Error::other)?);
            None
        },
        (Some(flag), Some(path), None) if flag == "--history" => {
            Some(std::path::PathBuf::from(path))
        },
        _ => {
            eprintln!("Usage: lm [--history transcript.txt]");
            eprintln!(
                "With --features headless: lm -p [--json] [PROMPT] | lm --headless | lm --chat"
            );
            #[cfg(feature = "headless")]
            eprintln!("{}", headless::HELP);
            return Ok(());
        },
    };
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
    #[cfg(feature = "fixture")]
    if let Some(port) = port {
        preview.fixture = Some(fixture::Client::new(port, tx.clone()));
    }
    let result = ratatui::run(|terminal| {
        execute!(io::stdout(), EnableBracketedPaste)?;
        // Reuse preferences already available before the first frame without
        // waiting on a slow home directory. The input producer starts below.
        if let Ok(Message::Layout(index)) = rx.try_recv() {
            preview.restore_layout(index, false);
        }
        #[cfg(feature = "headless")]
        if let Some(config) = config {
            preview.live = Some(live::Chat::start(config, tx.clone()));
        }
        let sender = tx.clone();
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
        let result = run(terminal, &mut preview, rx, sender, file);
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
    sender: std::sync::mpsc::SyncSender<Message>,
    file: Option<std::path::PathBuf>,
) -> io::Result<()> {
    let mut interacted = false;
    let area = terminal.get_frame().area();
    let mut size = (area.width, area.height);
    #[cfg(feature = "headless")]
    if let Some(chat) = &mut preview.live {
        chat.resize(size.0);
    }
    if file.is_some() {
        preview
            .history
            .start(sender.clone(), file.clone(), 0, size, KeyCode::End);
    }
    terminal.draw(|frame| view::draw(frame, preview))?;
    for message in rx {
        match message {
            #[cfg(feature = "fixture")]
            Message::Fixture(delta) => {
                if let Some(client) = &mut preview.fixture
                    && !client.receive(delta?)
                {
                    continue;
                }
            },
            #[cfg(feature = "headless")]
            Message::Live(event) => {
                if let Some(chat) = &mut preview.live {
                    chat.receive(event);
                }
            },
            Message::History(generation, page) => {
                if !preview.history.accept(generation, page) {
                    continue;
                }
            },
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
                    #[cfg(feature = "fixture")]
                    if let Some(client) = &mut preview.fixture {
                        match key.code {
                            KeyCode::Enter => client.submit(&mut preview.draft)?,
                            KeyCode::Char(c) if c.is_ascii_alphanumeric() || c == ' ' => {
                                preview.draft.push(c);
                            },
                            _ => continue,
                        }
                        terminal.draw(|frame| view::draw(frame, preview))?;
                        continue;
                    }
                    #[cfg(feature = "headless")]
                    if let Some(chat) = &mut preview.live {
                        let page = usize::from(size.1.saturating_sub(9).max(1));
                        let max = chat.rows.len().saturating_sub(page);
                        match key.code {
                            KeyCode::Enter => chat.submit(&mut preview.draft),
                            KeyCode::Esc => chat.cancel(),
                            KeyCode::PageUp => chat.scroll = (chat.scroll + page).min(max),
                            KeyCode::PageDown => chat.scroll = chat.scroll.saturating_sub(page),
                            KeyCode::Home => chat.scroll = max,
                            KeyCode::End => chat.scroll = 0,
                            KeyCode::F(2) => preview.key(key),
                            KeyCode::Backspace => preview.edit(None),
                            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                                preview.edit(Some(ch.encode_utf8(&mut [0; 4])))
                            },
                            _ => continue,
                        }
                        terminal.draw(|frame| view::draw(frame, preview))?;
                        continue;
                    }
                    if preview.history.open {
                        match key.code {
                            KeyCode::Esc => preview.history.close(),
                            KeyCode::PageUp
                            | KeyCode::PageDown
                            | KeyCode::Home
                            | KeyCode::End
                            | KeyCode::Up
                            | KeyCode::Down => {
                                preview.history.navigate(key.code, size);
                                continue;
                            },
                            _ => continue,
                        }
                    } else if preview.menu.is_none()
                        && matches!(key.code, KeyCode::PageUp | KeyCode::Home)
                    {
                        preview.first_run = false;
                        preview.history.start(
                            sender.clone(),
                            if preview.state.session == 0 {
                                file.clone()
                            } else {
                                None
                            },
                            preview.state.session,
                            size,
                            key.code,
                        );
                    } else {
                        preview.key(key);
                    }
                },
                Event::Paste(text) if preview.menu.is_none() && !preview.history.open => {
                    interacted = true;
                    preview.edit(Some(&text));
                },
                Event::Resize(w, h) => {
                    size = (w, h);
                    #[cfg(feature = "headless")]
                    if let Some(chat) = &mut preview.live {
                        chat.resize(w);
                    }
                    if preview.history.open {
                        preview.history.navigate(KeyCode::Null, size);
                        continue;
                    }
                },
                _ => continue,
            },
        }
        terminal.draw(|frame| view::draw(frame, preview))?;
    }
    Ok(())
}
