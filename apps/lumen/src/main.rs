//! Offline preview, explicit Moonkit sessions and scripted benchmark controls.
use std::{
    io,
    sync::mpsc::RecvTimeoutError,
    time::{Duration, Instant},
};

use {
    ratatui::crossterm::{
        event::{
            self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent,
            KeyEventKind, KeyModifiers,
        },
        execute,
    },
    unicode_segmentation::UnicodeSegmentation,
};

use catalog::{Item, Menu};

// keep-sorted start
#[cfg(feature = "headless")]
mod backend;
mod catalog;
#[cfg(feature = "headless")]
mod codex;
#[cfg(feature = "fixture")]
mod fixture;
#[cfg(feature = "headless")]
mod headless;
mod history;
#[cfg(feature = "headless")]
mod live;
#[cfg(feature = "headless")]
mod pane;
mod panels;
mod preferences;
mod report;
#[cfg(test)]
mod tests;
#[cfg(feature = "headless")]
mod tools;
mod view;
// keep-sorted end

/// Time each thinking dot stays lit.
const BEAT: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Preview {
    #[cfg(feature = "headless")]
    codex: Option<codex::Login>,
    #[cfg(feature = "headless")]
    codex_mode: codex::Mode,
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
    theme_navigated: bool,
    report: Option<report::Report>,
    report_draft: Option<report::Draft>,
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

    fn show(&mut self, menu: Option<Menu>) -> bool {
        if menu == Some(Menu::Compact) && self.state.compact() {
            self.show(None);
            self.notice = "Already summarized · 10k tokens";
            return true;
        }
        let selected = match menu {
            Some(Menu::Model) => self.model,
            Some(Menu::Theme) => self.state.theme,
            Some(Menu::Resume) => self.state.session,
            _ => 0,
        };
        if self.menu == menu
            && self.login_step.is_none()
            && self.query.is_empty()
            && self.selected == selected
            && self.notice.is_empty()
        {
            return false;
        }
        self.menu = menu;
        self.login_step = None;
        self.query.clear();
        self.selected = selected;
        self.notice = "";
        true
    }

    fn matches(&self) -> impl Iterator<Item = (usize, &'static Item)> {
        let mut query = self.query.to_lowercase();
        if self.menu_report().is_some() {
            query = report::COMMAND.into();
        }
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

    /// What follows `/report` in the command picker, whose filter has no slash.
    fn menu_report(&self) -> Option<String> {
        if self.menu != Some(Menu::Commands) {
            return None;
        }
        let typed = self.query.trim_start_matches('/');
        report::command(&format!("/{typed}")).map(str::to_owned)
    }

    fn codex_panel(&self) -> bool {
        self.menu == Some(Menu::Login)
            && self
                .login_step
                .is_some_and(|step| step.name == catalog::CODEX.name)
    }

    fn quit_command(&self) -> bool {
        if self.history.open || self.report.is_some() {
            return false;
        }
        #[cfg(feature = "headless")]
        if self
            .live
            .as_ref()
            .is_some_and(|chat| chat.help || chat.notice.is_some() || chat.models.picker.is_some())
        {
            return false; // A rejected paste blocks Enter until the draft is edited.
        }
        #[cfg(feature = "headless")]
        if let Some(action) = self.command() {
            return action == live::Action::Quit;
        }
        match self.menu {
            Some(Menu::Commands) => self
                .matches()
                .nth(self.selected)
                .is_some_and(|(_, item)| catalog::is_quit(item.name)),
            // Live chat and bracketed paste put the entire command in the draft.
            None => catalog::is_quit(&self.draft),
            _ => false,
        }
    }

    fn choose(&mut self) -> bool {
        let Some(menu) = self.menu else {
            if let Some(words) = report::command(&self.draft).map(str::to_owned) {
                self.open_report(&words);
                self.draft.clear();
                return true;
            }
            let notice = "Offline preview · no message sent";
            let changed = self.notice != notice;
            self.notice = notice;
            return changed;
        };
        let Some((index, item)) = self.matches().nth(self.selected) else {
            return false;
        };
        if let Some(next) = item.next {
            return self.show(Some(next));
        }
        match menu {
            Menu::Commands if item.name == report::COMMAND => {
                let words = self.menu_report().unwrap_or_default();
                self.open_report(&words);
                self.show(None);
            },
            Menu::Commands => return false, // Exit commands are handled by the event loop.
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
            Menu::Jobs | Menu::Mcp | Menu::Permissions => {
                return self.state.activate(menu, index, item);
            },
            Menu::Usage | Menu::Context | Menu::Shortcuts => return self.show(None),
            Menu::Approval => {
                self.show(None);
                self.notice = if index == 0 {
                    "Denied · demo only"
                } else {
                    "Allowed once · nothing executed"
                };
            },
        }
        true
    }

    fn edit(&mut self, text: Option<&str>) -> bool {
        if let Some(report) = &mut self.report {
            return report.edit(text);
        }
        if self.history.open
            || self.login_step.is_some()
            || self.menu.is_some_and(|menu| !menu.searchable())
        {
            return false;
        }
        #[cfg(feature = "headless")]
        if let Some(chat) = &mut self.live {
            return chat.edit(&mut self.draft, text);
        }
        let field = if self.menu.is_some() {
            &mut self.query
        } else {
            &mut self.draft
        };
        let before = field.len();
        if let Some(text) = text {
            field.extend(
                text.chars()
                    .filter(|ch| !ch.is_control())
                    .take(2048usize.saturating_sub(field.chars().count())),
            );
        } else if let Some((idx, _)) = field.grapheme_indices(true).next_back() {
            field.truncate(idx);
        }
        if field.len() == before {
            return false;
        }
        if self.menu.is_some() {
            self.selected = 0;
        }
        self.first_run = false;
        self.notice = "";
        true
    }

    fn animating(&self) -> bool {
        if self.report.is_some() {
            return false;
        }
        #[cfg(feature = "headless")]
        return self.live.as_ref().is_some_and(live::Chat::animating);
        #[cfg(not(feature = "headless"))]
        false
    }

    fn tick(&mut self) {
        #[cfg(feature = "headless")]
        if let Some(chat) = &mut self.live {
            chat.tick();
        }
    }

    // An otherwise ignored first key still dismisses the Bare layout hint.
    fn key(&mut self, key: KeyEvent) -> bool {
        let hint = std::mem::take(&mut self.first_run);
        self.apply_key(key) || hint
    }

    fn apply_key(&mut self, key: KeyEvent) -> bool {
        use KeyCode::{BackTab, Backspace, Char, Down, Enter, Esc, Tab, Up};
        if self.menu == Some(Menu::Theme) {
            let count = catalog::THEMES.len();
            let next = match key.code {
                KeyCode::Left | Up | BackTab => Some((self.selected + count - 1) % count),
                KeyCode::Right | Down | Tab | KeyCode::F(2) => Some((self.selected + 1) % count),
                _ => None,
            };
            if let Some(index) = next {
                self.theme_navigated = true;
                self.selected = index;
                return true;
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let menu = match key.code {
                Char('o')
                    if self.menu.is_none()
                        && self.state.session == 0
                        && catalog::THEMES[self.state.theme].name == "Bare" =>
                {
                    self.tools_expanded = !self.tools_expanded;
                    return true;
                },
                Char('p') => Menu::Commands,
                Char('r') => Menu::Resume,
                Char('k') => Menu::Model,
                Char('l') => Menu::Login,
                Char('s') => Menu::Skills,
                _ => return false,
            };
            return self.show(Some(menu));
        }
        if self.login_step.is_some() {
            if key.code == Esc {
                self.login_step = None;
                return true;
            }
            return false;
        }
        match key.code {
            Esc if self.menu == Some(Menu::Api) => {
                self.show(Some(Menu::Login));
                self.selected = Menu::Login
                    .entries()
                    .iter()
                    .position(|entry| entry.next == Some(Menu::Api))
                    .unwrap_or_default();
                true
            },
            Esc => self.show(None),
            Enter => self.choose(),
            Char('/') if self.menu.is_none() && self.draft.is_empty() => {
                self.show(Some(Menu::Commands))
            },
            KeyCode::F(1) => self.show(Some(Menu::Shortcuts)),
            KeyCode::F(2) => {
                self.layout_changed = true;
                self.state.theme = (self.state.theme + 1) % catalog::THEMES.len();
                self.show(None);
                true
            },
            Char('@' | '$')
                if self.menu.is_none()
                    && (self.draft.is_empty() || self.draft.ends_with(char::is_whitespace)) =>
            {
                self.show(Some(if key.code == Char('@') {
                    Menu::Files
                } else {
                    Menu::Skills
                }))
            },
            Char(ch) => self.edit(Some(ch.encode_utf8(&mut [0; 4]))),
            Backspace if self.menu == Some(Menu::Commands) && self.query.is_empty() => {
                self.show(None)
            },
            Backspace => self.edit(None),
            Up | BackTab if self.selected > 0 => {
                self.selected -= 1;
                true
            },
            Down | Tab if self.matches().nth(self.selected + 1).is_some() => {
                self.selected += 1;
                true
            },
            _ => false,
        }
    }
}

enum Message {
    // keep-sorted start
    #[cfg(feature = "headless")]
    Codex(codex::Event),
    #[cfg(feature = "fixture")]
    Fixture(io::Result<Option<String>>),
    History(u64, io::Result<history::Page>),
    Input(io::Result<Event>),
    Layout(Option<usize>),
    #[cfg(feature = "headless")]
    Live(live::Event),
    ReportFailed,
    // keep-sorted end
}

fn main() -> io::Result<()> {
    use std::{sync::mpsc, thread};
    let mut args = std::env::args_os().skip(1);
    #[cfg(feature = "headless")]
    let mut config = None;
    #[cfg(feature = "headless")]
    let mut device_login = None;
    #[cfg(feature = "fixture")]
    let mut port = None;
    let file = match (args.next(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some(flag), None, None) if flag == "--version" || flag == "-V" => {
            println!("lm {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        },
        (Some(flag), None, None) if flag == "--codex" => {
            #[cfg(not(feature = "headless"))]
            return Err(io::Error::other(
                "rebuild lm with --features headless for Codex device login",
            ));
            #[cfg(feature = "headless")]
            {
                device_login = Some(codex::Mode::default());
                None
            }
        },
        #[cfg(all(feature = "headless", unix))]
        (Some(flag), Some(option), None) if flag == "--codex" && option == "--logout" => {
            return codex::logout();
        },
        #[cfg(feature = "headless")]
        (Some(flag), Some(option), None) if flag == "--codex" && option == "--temporary" => {
            device_login = Some(codex::Mode::Temporary);
            None
        },
        (Some(flag), ..) if flag == "--chat" || flag == "-p" || flag == "--headless" => {
            #[cfg(feature = "headless")]
            {
                config = headless::run().map_err(io::Error::other)?;
                if config.is_none() {
                    return Ok(());
                }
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
            eprintln!("Usage: lm [--history transcript.txt | --version]");
            eprintln!("Quit with Ctrl+C or Ctrl+Q, or enter /quit or /exit in the composer.");
            #[cfg(not(feature = "headless"))]
            eprintln!("Rebuild with --features headless to enable live chat and Codex login.");
            #[cfg(feature = "headless")]
            eprintln!(
                "Live: lm --codex [--temporary | --logout] | lm --chat | lm -p [--json] [PROMPT] | lm --headless"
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
        #[cfg(feature = "headless")]
        if let Some(mode) = device_login {
            preview.codex_mode = mode;
            preview.show(Some(Menu::Login));
            preview.login_step = Some(&catalog::CODEX);
            preview.codex = Some(codex::Login::start(tx.clone(), mode));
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
        let area = terminal.get_frame().area();
        let result = run(
            &mut preview,
            rx,
            sender,
            file,
            (area.width, area.height),
            |app| terminal.draw(|frame| view::draw(frame, app)).map(|_| ()),
        );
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
    preview: &mut Preview,
    rx: std::sync::mpsc::Receiver<Message>,
    sender: std::sync::mpsc::SyncSender<Message>,
    file: Option<std::path::PathBuf>,
    mut size: (u16, u16),
    mut draw: impl FnMut(&Preview) -> io::Result<()>,
) -> io::Result<()> {
    let mut interacted = false;
    #[cfg(feature = "headless")]
    if let Some(chat) = &mut preview.live {
        chat.resize(size.0, size.1);
    }
    if file.is_some() {
        preview
            .history
            .start(sender.clone(), file.clone(), 0, size, KeyCode::End);
    }
    draw(preview)?;
    let mut beat = Instant::now() + BEAT;
    loop {
        // Only visible thinking dots need a timer. Otherwise sleep until a message.
        let message = if preview.animating() {
            match rx.recv_timeout(beat.saturating_duration_since(Instant::now())) {
                Ok(message) => message,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    preview.tick();
                    beat = Instant::now() + BEAT;
                    draw(preview)?;
                    continue;
                },
            }
        } else {
            let Ok(message) = rx.recv() else {
                break;
            };
            beat = Instant::now() + BEAT;
            message
        };
        match message {
            #[cfg(feature = "headless")]
            Message::Codex(event) => {
                if !event.apply(preview, &sender, size) {
                    continue;
                }
            },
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
                if let live::Event::Update(backend::Update::Report(draft)) = &event {
                    preview.report_draft = Some(draft.clone());
                }
                let Some(chat) = &mut preview.live else {
                    continue;
                };
                let transcript_only = matches!(
                    event,
                    live::Event::Update(
                        backend::Update::Delta { .. } | backend::Update::Tool { .. }
                    )
                );
                // The report covers the chat.
                if !chat.receive(event, preview.draft.is_empty())
                    || !view::fits(size)
                    || preview.report.is_some()
                {
                    continue;
                }
                if transcript_only && chat.overlay_visible(&preview.draft) {
                    continue;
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
            Message::ReportFailed => {
                if !preview.report.as_mut().is_some_and(report::Report::failed) {
                    continue;
                }
            },
            Message::Input(input) => match input? {
                // A tmux split can shrink below the point where the draft or
                // a selection is visible. Never act on unseen input.
                Event::Key(key) if !view::fits(size) && !quit(key) => continue,
                Event::Paste(_) if !view::fits(size) => continue,
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    if quit(key) || (key.code == KeyCode::Enter && preview.quit_command()) {
                        #[cfg(feature = "headless")]
                        if let Some(chat) = &mut preview.live {
                            chat.cancel();
                        }
                        break;
                    }
                    interacted = true;
                    if let Some(changed) = preview.report_key(key, &sender)? {
                        if changed {
                            draw(preview)?;
                        }
                        continue;
                    }
                    #[cfg(feature = "headless")]
                    if preview.codex_panel() {
                        match key.code {
                            KeyCode::Esc => {
                                preview.codex = None;
                                preview.login_step = None;
                            },
                            KeyCode::Enter
                                if preview.codex.as_ref().is_none_or(|login| {
                                    matches!(login.stage, codex::Stage::Failed(_))
                                }) =>
                            {
                                preview.codex =
                                    Some(codex::Login::start(sender.clone(), preview.codex_mode));
                            },
                            _ => continue,
                        }
                        draw(preview)?;
                        continue;
                    }
                    #[cfg(feature = "fixture")]
                    if let Some(client) = &mut preview.fixture {
                        match key.code {
                            KeyCode::Enter => client.submit(&mut preview.draft)?,
                            KeyCode::Char(c) if c.is_ascii_alphanumeric() || c == ' ' => {
                                preview.draft.push(c);
                            },
                            _ => continue,
                        }
                        draw(preview)?;
                        continue;
                    }
                    #[cfg(feature = "headless")]
                    if let Some(changed) = preview.command_key(key) {
                        if changed {
                            draw(preview)?;
                        }
                        continue;
                    }
                    #[cfg(feature = "headless")]
                    if let Some(chat) = &mut preview.live {
                        let changed = match key.code {
                            _ if chat.models.picker.is_some() => chat.model_key(key),
                            KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                chat.open_models("");
                                true
                            },
                            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                chat.restore_prompt(&mut preview.draft)
                            },
                            KeyCode::Enter => chat.submit(&mut preview.draft),
                            KeyCode::Esc if chat.pane_over_chat() => chat.toggle_pane(),
                            KeyCode::Esc => {
                                chat.cancel();
                                continue; // The worker reports the visible outcome.
                            },
                            KeyCode::F(2) => preview.key(key),
                            KeyCode::F(3) => chat.toggle_pane(),
                            KeyCode::F(5) => {
                                chat.refresh_models();
                                true
                            },
                            KeyCode::Backspace => preview.edit(None),
                            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                                preview.edit(Some(ch.encode_utf8(&mut [0; 4])))
                            },
                            _ => chat
                                .edit_key(&mut preview.draft, key)
                                .unwrap_or_else(|| chat.navigate(key.code)),
                        };
                        if !changed {
                            continue;
                        }
                        draw(preview)?;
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
                    } else if !preview.key(key) {
                        continue;
                    }
                },
                Event::Paste(text) => {
                    if !preview.edit(Some(&text)) {
                        continue;
                    }
                    interacted = true;
                },
                Event::Resize(w, h) => {
                    size = (w, h);
                    #[cfg(feature = "headless")]
                    if let Some(chat) = &mut preview.live {
                        chat.resize(w, h);
                    }
                    if preview.history.open {
                        preview.history.navigate(KeyCode::Null, size);
                        continue;
                    }
                },
                _ => continue,
            },
        }
        draw(preview)?;
    }
    Ok(())
}
