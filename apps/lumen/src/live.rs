//! The UI keeps display rows and at most one recoverable prompt. The worker owns the provider and private history.
use std::{
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
    thread,
};

use {ratatui::crossterm::event::KeyCode, tokio_util::sync::CancellationToken};
// keep-sorted start
mod commands;
mod editor;
mod models;
mod rows;
// keep-sorted end
use rows::Rows;
pub(super) use {
    commands::{Action, Choice},
    models::{Models, model_query},
};

use crate::{
    Message,
    backend::{Config, Retry, Session, ToolStatus, Update},
    pane::{Pane, Place},
};

enum Request {
    // keep-sorted start
    Models,
    Turn {
        model: Arc<str>,
        prompt: String,
        stop: CancellationToken,
    },
    // keep-sorted end
}

pub(super) enum Event {
    // keep-sorted start
    Finished(Result<String, String>),
    Models(Result<Vec<String>, &'static str>),
    Ready,
    Retrying(Retry),
    Update(Update),
    // keep-sorted end
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Role {
    // keep-sorted start
    Assistant,
    Error,
    Tool,
    User,
    // keep-sorted end
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Notice {
    // keep-sorted start
    Command(&'static str),
    EditRequired,
    NoPane,
    RejectedPaste(&'static str),
    // keep-sorted end
}

impl Notice {
    pub fn message(self) -> &'static str {
        match self {
            Self::EditRequired => "Paste ignored · edit to send",
            Self::NoPane => "No pane yet · F3 when available",
            Self::Command(message) | Self::RejectedPaste(message) => message,
        }
    }
}

enum State {
    // keep-sorted start
    Idle,
    Interrupted(String),
    Opening,
    Running {
        model: Arc<str>,
        stop: CancellationToken,
        prompt: String,
        retry: Option<Retry>,
    },
    Unavailable,
    // keep-sorted end
}

pub(super) struct Chat {
    requests: SyncSender<Request>,
    state: State,
    pub notice: Option<Notice>,
    pub command_index: usize,
    pub help: bool,
    cursor: editor::Cursor,
    pub models: Models,
    pub access: &'static str,
    pub destination: String,
    pub pane: Pane,
    size: (u16, u16),
    rows: Rows,
    trimmed: bool,
    width: usize,
    page: usize,
    pub scroll: usize,
    streamed: bool,
    beat: u16,
}

/// Some local models reject every tool, so both can be turned off.
fn agent_tools() -> bool {
    std::env::var_os("LM_PANE").is_none_or(|value| value != "0")
}

fn worker(
    open: impl FnOnce() -> crate::backend::Result<Session>,
    tx: &tokio::sync::mpsc::Sender<Event>,
    rx: mpsc::Receiver<Request>,
) -> crate::backend::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut session = open()?;
    if agent_tools() {
        session.enable_pane();
        session.enable_report();
    }
    let status = tx.clone();
    session.on_retry(move |retry| {
        // Advisory only. A slow terminal must never block cancellation.
        let _ = status.try_send(Event::Retrying(retry));
    });
    let send = |event| tx.blocking_send(event).is_ok();
    if !send(Event::Ready) {
        return Ok(());
    }
    for request in rx {
        let (prompt, stop, model) = match request {
            Request::Models => {
                if !send(Event::Models(runtime.block_on(session.models()))) {
                    break;
                }
                continue;
            },
            Request::Turn {
                prompt,
                stop,
                model,
            } => (prompt, stop, model),
        };
        session.select(&model);
        let result = runtime
            .block_on(session.turn(prompt, stop, |update| async move {
                tx.send(Event::Update(update))
                    .await
                    .map_err(|_| std::io::ErrorKind::BrokenPipe.into())
            }))
            .map_err(|error| {
                if matches!(
                    error.downcast_ref::<moonkit_harness::Error>(),
                    Some(moonkit_harness::Error::Cancelled)
                ) {
                    return if session.has_workspace() {
                        "Stopped · a file operation may still finish".to_owned()
                    } else {
                        "Stopped".to_owned()
                    };
                }
                if matches!(
                    error.downcast_ref::<moonkit_harness::Error>(),
                    Some(moonkit_harness::Error::Provider(
                        moonkit_llm::Error::ModelNotFound
                    ))
                ) {
                    return "Model unavailable · Ctrl+K to choose · F5 to refresh".to_owned();
                }
                error.to_string()
            });
        if !send(Event::Finished(result)) {
            break;
        }
    }
    Ok(())
}

impl Chat {
    pub fn start(config: Config, tx: SyncSender<Message>) -> Self {
        let access = if config.create {
            "Read + create"
        } else if config.workspace.is_some() {
            "Read only"
        } else {
            "No files"
        };
        let destination = url::Url::parse(&config.base)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default();
        Self::connect(
            Some(clean(config.model.chars()).replace('\n', " ")),
            destination,
            access,
            tx,
            move || Session::open(config),
        )
    }

    pub fn codex(account: crate::codex::Account, tx: SyncSender<Message>) -> Self {
        Self::connect(
            None,
            "https://chatgpt.com".into(),
            "No files",
            tx,
            move || Ok(Session::codex(account)),
        )
    }

    fn connect(
        model: Option<String>,
        destination: String,
        access: &'static str,
        tx: SyncSender<Message>,
        open: impl FnOnce() -> crate::backend::Result<Session> + Send + 'static,
    ) -> Self {
        let (requests, rx) = mpsc::sync_channel(1);
        let chat = Self {
            requests,
            state: State::Opening,
            notice: None,
            command_index: 0,
            help: false,
            cursor: editor::Cursor::default(),
            models: Models::new(model),
            destination,
            access,
            pane: Pane::default(),
            size: (80, 0),
            rows: Rows::default(),
            trimmed: false,
            scroll: 0,
            width: 80,
            page: 1,
            streamed: false,
            beat: 0,
        };
        // Keep the synchronous terminal bus off the single-thread executor.
        // A stalled UI must allow the runner to poll cancellation.
        let (output, mut events) = tokio::sync::mpsc::channel(1);
        thread::spawn(move || {
            while let Some(event) = events.blocking_recv() {
                if tx.send(Message::Live(event)).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            if let Err(err) = worker(open, &output, rx) {
                let _ = output.blocking_send(Event::Finished(Err(err.to_string())));
            }
        });
        chat
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    pub fn running_model(&self) -> Option<&str> {
        match &self.state {
            State::Running { model, .. } => Some(model),
            _ => None,
        }
    }

    pub fn ready(&self) -> bool {
        matches!(
            self.state,
            State::Idle | State::Interrupted(_) | State::Running { .. }
        )
    }

    /// Asking sends a turn, so the chat must be free and hold something.
    /// An interrupted prompt stays recoverable until the user decides.
    pub fn can_draft_report(&self) -> bool {
        matches!(self.state, State::Idle)
            && agent_tools()
            && !self.is_empty()
            && self.models.current().is_some()
    }

    pub fn interrupted(&self) -> bool {
        matches!(self.state, State::Interrupted(_))
    }

    pub fn retry(&self) -> Option<Retry> {
        match self.state {
            State::Running { retry, .. } => retry,
            _ => None,
        }
    }

    pub fn at_trimmed_start(&self) -> bool {
        self.trimmed && self.scroll + self.page >= self.rows.len()
    }

    /// Recover the original text locally. Never replay a possibly billed
    /// request or overwrite a follow-up drafted while the reply streamed.
    pub fn restore_prompt(&mut self, draft: &mut String) -> bool {
        if !draft.is_empty() || matches!(self.notice, Some(Notice::RejectedPaste(_))) {
            return false;
        }
        let State::Interrupted(prompt) = &mut self.state else {
            return false;
        };
        self.notice = None;
        *draft = std::mem::take(prompt);
        self.state = State::Idle;
        self.cursor = editor::Cursor::default();
        self.command_index = 0;
        self.follow();
        true
    }

    fn follow(&mut self) {
        if self.pane_over_chat() {
            self.toggle_pane();
        }
        self.scroll = 0;
    }

    pub fn navigate(&mut self, code: KeyCode) -> bool {
        if matches!(code, KeyCode::Up | KeyCode::Down) || self.pane_over_chat() {
            return self.pane.navigate(code, self.size);
        }
        let page = self.page;
        let max = self.rows.len().saturating_sub(page);
        let before = self.scroll;
        self.scroll = match code {
            KeyCode::PageUp => (before + page).min(max),
            KeyCode::PageDown => before.saturating_sub(page),
            KeyCode::Home => max,
            KeyCode::End => 0,
            _ => return false,
        };
        before != self.scroll
    }

    pub fn cancel(&mut self) {
        if let State::Running { stop, .. } = &self.state {
            stop.cancel();
        }
    }

    pub fn submit(&mut self, draft: &mut String) -> bool {
        if self.notice.is_some() || draft.trim().is_empty() || self.models.picker.is_some() {
            return false;
        }
        if let Some(query) = model_query(draft) {
            self.open_models(query);
            self.cursor = editor::Cursor::default();
            draft.clear();
            return true;
        }
        if let Some(message) = self.local_notice(draft) {
            self.notice = Some(message);
            return true;
        }
        if !matches!(self.state, State::Idle | State::Interrupted(_)) {
            return false;
        }
        let Some(model) = self.models.for_turn() else {
            // Initial Codex discovery can fail too. Let the user retry
            // without clearing or automatically sending the draft.
            self.open_models("");
            return true;
        };
        let stop = CancellationToken::new();
        if self
            .requests
            .try_send(Request::Turn {
                model: model.clone(),
                prompt: draft.clone(),
                stop: stop.clone(),
            })
            .is_err()
        {
            self.append(Role::Error, "Worker unavailable. Restart lm.", true);
            return true;
        }
        self.follow();
        self.streamed = false;
        self.beat = 0;
        self.append(Role::User, draft, true);
        self.state = State::Running {
            model,
            stop,
            prompt: std::mem::take(draft),
            retry: None,
        };
        self.cursor = editor::Cursor::default();
        true
    }

    /// Apply every update, but only request a frame for a visible change.
    pub fn receive(&mut self, event: Event, draft_empty: bool) -> bool {
        let resumed = if matches!(event, Event::Update(_))
            && let State::Running { retry, .. } = &mut self.state
        {
            retry.take().is_some()
        } else {
            false
        };
        let changed = match event {
            Event::Retrying(reason) => {
                let State::Running { retry, .. } = &mut self.state else {
                    return false;
                };
                retry.replace(reason) != Some(reason)
            },
            Event::Models(result) => {
                self.models.received(result);
                true
            },
            Event::Ready => {
                self.state = State::Idle;
                if self.models.current().is_none() {
                    self.models.load(&self.requests);
                }
                true
            },
            Event::Update(Update::Delta { text }) => {
                if !text.contains(|ch: char| !ch.is_control() || matches!(ch, '\n' | '\t')) {
                    return false;
                }
                let text = if self.streamed {
                    text.as_str()
                } else {
                    text.trim_start_matches('\n')
                };
                if text.is_empty() {
                    return false;
                }
                let changed = self.append(Role::Assistant, text, !self.streamed);
                self.streamed = true;
                changed
            },
            Event::Update(Update::Panel(section)) => {
                // Text after the call starts a paragraph of its own.
                let waiting = self.waiting();
                self.streamed = false;
                let changed = self.pane.set(section, self.size);
                if !self.pane.is_empty() && self.notice == Some(Notice::NoPane) {
                    self.notice = None;
                }
                if changed {
                    self.resize(self.size.0, self.size.1);
                }
                changed || waiting != self.waiting()
            },
            Event::Update(Update::Report(_)) => {
                self.streamed = false;
                self.append(Role::Tool, "Report drafted · /report to review", true)
            },
            Event::Update(Update::Tool { name, path, status }) => {
                self.streamed = false;
                let mut label = name;
                if !path.is_empty() {
                    label.push_str("  ");
                    label.push_str(&path);
                }
                match status {
                    ToolStatus::Done => self.append(Role::Tool, &label, true),
                    ToolStatus::Failed(reason) => {
                        label.push_str(" · ");
                        label.push_str(reason);
                        self.append(Role::Error, &label, true)
                    },
                }
            },
            Event::Finished(result) => {
                if result.is_err() && self.notice == Some(Notice::NoPane) {
                    self.notice = None;
                }
                // A pinned page hides success unless a busy hint is still visible.
                let status_changed = self.scroll == 0
                    || (self.busy()
                        && (draft_empty
                            || self.pane_over_chat()
                            || self.models.picker.is_some()
                            || self.running_model() != self.models.current()))
                    || result.is_err();
                if let State::Running { prompt, .. } =
                    std::mem::replace(&mut self.state, State::Unavailable)
                {
                    self.state = if result.is_err() {
                        State::Interrupted(prompt)
                    } else {
                        State::Idle
                    };
                }
                let changed = match result {
                    Ok(text) if !self.streamed && !text.is_empty() => {
                        self.append(Role::Assistant, &text, true)
                    },
                    Err(err) => self.append(Role::Error, &err, true),
                    _ => false,
                };
                changed || status_changed
            },
        };
        changed || resumed
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// A reply is due and nothing is arriving: before its first text, and
    /// again after each tool call. Hidden while reading history.
    fn waiting(&self) -> bool {
        self.busy() && !self.streamed && self.scroll == 0
    }

    /// Which dot is lit and the gap before the next reply.
    pub fn dots(&self) -> Option<(u16, u16)> {
        let gap = self.rows.gap(Role::Assistant).into();
        self.waiting().then_some((self.beat % 3, gap))
    }

    /// Whether the event loop should keep a timer for the dots.
    pub fn animating(&self) -> bool {
        self.waiting()
            && !self.help
            && !self.pane_over_chat()
            && self.models.picker.is_none()
            && crate::view::fits(self.size)
    }

    pub fn tick(&mut self) {
        self.beat = (self.beat + 1) % 3;
    }

    pub fn visible_height(&self) -> u16 {
        self.rows.len().min(self.page) as u16
    }

    pub fn visible(&self) -> impl Iterator<Item = (Role, &str, bool)> {
        // Walk from the tail on the common follow path.
        self.rows.iter().rev().skip(self.scroll).take(self.page)
    }

    pub fn toggle_pane(&mut self) -> bool {
        let changed = self.pane.toggle(self.size);
        if changed {
            self.resize(self.size.0, self.size.1);
        }
        changed
    }

    /// The pane has content that F3 would show.
    pub fn pane_closed(&self) -> bool {
        !self.pane.is_empty() && self.pane.place(self.size.0) == Place::Hidden
    }

    pub fn pane_over_chat(&self) -> bool {
        self.pane.place(self.size.0) == Place::Over
    }

    pub fn overlay_visible(&self, draft: &str) -> bool {
        self.pane_over_chat()
            && !self.help
            && self.models.picker.is_none()
            && self.choices(draft).is_empty()
    }

    pub fn resize(&mut self, columns: u16, height: u16) {
        self.size = (columns, height);
        if !crate::view::fits(self.size) {
            return;
        }
        self.pane.clamp(self.size);
        let columns = self.pane.chat_width(columns);
        let top = self.rows.len().saturating_sub(self.scroll + self.page);
        self.page = usize::from(height - 9);
        let width = usize::from(columns - 6);
        let anchor = if self.width != width {
            self.width = width;
            self.rows.reflow(width, top)
        } else {
            top
        };
        if self.scroll != 0 {
            self.scroll = self.rows.len().saturating_sub(anchor + self.page);
        }
        self.trimmed |= self.rows.trim() > 0;
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(self.page));
    }

    fn append(&mut self, role: Role, text: &str, start: bool) -> bool {
        let previous = self.rows.len();
        let display = match role {
            Role::User => clean(draft_chars(text.trim_matches(['\r', '\n']))),
            _ => clean(text.chars()),
        };
        let evicted = self.rows.append(role, &display, start, self.width);
        self.trimmed |= evicted > 0;
        let pinned = self.scroll != 0;
        if pinned {
            self.scroll = (self.scroll + self.rows.len() + evicted).saturating_sub(previous);
        }
        let max = self.rows.len().saturating_sub(self.page);
        let changed = !pinned || self.scroll == 0 || self.scroll > max;
        self.scroll = self.scroll.min(max);
        changed
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// tmux normally pastes newlines as CR. Treat CR, LF and CRLF alike
/// for display only, leaving the prompt and editor offsets intact.
pub(super) fn draft_chars(text: &str) -> impl Iterator<Item = char> {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || match chars.next()? {
        '\r' => {
            chars.next_if_eq(&'\n');
            Some('\n')
        },
        ch => Some(ch),
    })
}

fn clean(chars: impl Iterator<Item = char>) -> String {
    chars
        .map(|ch| {
            if ch == '\t' {
                ' '
            } else {
                ch
            }
        })
        .filter(|ch| *ch == '\n' || !ch.is_control())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> State {
        State::Running {
            model: "fixture".into(),
            stop: CancellationToken::new(),
            prompt: "test".into(),
            retry: None,
        }
    }

    fn chat() -> Chat {
        let (tx, _) = mpsc::sync_channel(1);
        Chat::start(
            Config {
                base: "http://localhost:1234/v1".to_owned(),
                model: "fixture".to_owned(),
                workspace: None,
                create: false,
            },
            tx,
        )
    }

    #[test]
    fn reflows_unicode_and_preserves_scroll_while_streaming() {
        let mut chat = chat();
        chat.resize(40, 13);
        let text = "界".repeat(30);
        chat.append(Role::Assistant, &text, true);
        assert_eq!(chat.rows.len(), 2);
        chat.resize(90, 13);
        assert_eq!(chat.rows.iter().next().unwrap().1, text);
        chat.append(Role::Assistant, "\n\nsecond\na\nb", false);
        chat.scroll = 1;
        chat.append(Role::Assistant, "\nthird\x1b", false);
        assert_eq!(chat.scroll, 2);
        assert_eq!(chat.rows.iter().next_back().unwrap().1, "third");
        chat.resize(40, 13);
        assert_eq!(chat.rows.iter().nth(2).unwrap().1, "");
        assert_eq!(chat.rows.iter().nth(3).unwrap().1, "second");
    }

    #[test]
    fn resize_keeps_the_readers_logical_line() {
        let mut chat = chat();
        chat.resize(40, 13);
        chat.append(Role::Assistant, &"0123456789".repeat(10), true);
        chat.append(Role::Assistant, "\nanchor\nb\nc\nd\ne\nf\ng\nh", false);
        chat.navigate(KeyCode::PageUp);
        assert_eq!(chat.visible().last().unwrap().1, "anchor");
        chat.resize(180, 13);
        assert_eq!(chat.visible().last().unwrap().1, "anchor");
    }

    #[test]
    fn streamed_graphemes_wrap_like_a_complete_answer() {
        for (padding, glyph) in [
            (33, "♈︎"),
            (32, "👩‍💻"),
            (33, "❤️"),
            (32, "🇫🇷"),
            (33, "e\u{301}"),
        ] {
            let prefix = "x".repeat(padding);
            let mut whole = chat();
            whole.resize(40, 13);
            whole.append(Role::Assistant, &format!("{prefix}{glyph}!"), true);
            for (split, _) in glyph.char_indices().skip(1) {
                let mut streamed = chat();
                streamed.resize(40, 13);
                let (left, right) = glyph.split_at(split);
                streamed.append(Role::Assistant, &format!("{prefix}{left}"), true);
                streamed.append(Role::Assistant, &format!("{right}!"), false);
                assert!(
                    streamed.rows.iter().eq(whole.rows.iter()),
                    "{glyph} split at {split}"
                );
            }
        }
    }

    #[test]
    fn history_only_redraws_when_visible_rows_or_the_hint_change() {
        let mut chat = chat();
        chat.resize(92, 30);
        chat.state = running();
        let delta = |text: &str| Event::Update(Update::Delta { text: text.into() });
        assert!(chat.receive(delta(&"row\n".repeat(40)), true));
        assert!(chat.navigate(KeyCode::PageUp));
        for _ in 0..100 {
            assert!(!chat.receive(delta("more\n"), true));
        }
        assert!(!chat.receive(
            Event::Update(Update::Tool {
                name: "read_file".into(),
                path: "notes".into(),
                status: ToolStatus::Done,
            }),
            true
        ));
        assert!(chat.receive(Event::Finished(Ok("done".into())), true));
        assert!(chat.navigate(KeyCode::End));
        assert_eq!(chat.rows.iter().next_back().unwrap().1, "done");
        assert!(!chat.receive(delta("\x1b"), true));
        assert!(chat.receive(delta("visible"), true));
    }

    #[test]
    fn eviction_redraws_only_once_it_reaches_the_pinned_page() {
        let mut chat = chat();
        chat.resize(92, 30);
        chat.append(Role::Assistant, &"row\n".repeat(8191), true);
        chat.navigate(KeyCode::Home);
        chat.navigate(KeyCode::PageDown);
        assert!(!chat.append(Role::Assistant, &"new\n".repeat(21), false));
        assert!(chat.append(Role::Assistant, "more\n", false));
        chat.state = running();
        assert!(!chat.receive(Event::Finished(Ok(String::new())), false));
        chat.resize(92, 9000);
        assert_eq!(chat.scroll, 0);
    }

    #[test]
    fn waiting_for_text_never_displaces_transcript_rows() {
        let mut chat = chat();
        chat.resize(92, 30);
        chat.append(Role::User, "hello", true);
        assert!(!chat.animating());
        chat.state = running();
        assert!(chat.animating());
        assert_eq!((chat.dots(), chat.visible_height()), (Some((0, 1)), 1));
        chat.tick();
        assert_eq!(chat.dots(), Some((1, 1)));
        let delta = |text: &str| Event::Update(Update::Delta { text: text.into() });
        chat.receive(delta(&"row\n".repeat(40)), true);
        assert!(!chat.animating());
        assert_eq!(chat.visible_height(), 21);
        let tool = Update::Tool {
            name: "read_file".into(),
            path: "notes".into(),
            status: ToolStatus::Done,
        };
        chat.receive(Event::Update(tool), true);
        assert!(chat.animating());
        assert_eq!(chat.visible_height(), 21);
        assert_eq!(chat.visible().count(), 21);
        assert_eq!(chat.visible().next().unwrap().1, "read_file  notes");
        chat.navigate(KeyCode::PageUp);
        assert!(!chat.animating());
        assert_eq!(chat.visible_height(), 21);
        chat.navigate(KeyCode::End);
        chat.receive(Event::Finished(Ok("done".into())), true);
        assert_eq!(chat.dots(), None);
    }

    #[test]
    fn entries_are_spaced_and_marked_once() {
        let mut chat = chat();
        chat.resize(92, 30);
        let delta = |text: &str| Event::Update(Update::Delta { text: text.into() });
        let tool = || {
            Event::Update(Update::Tool {
                name: "read".into(),
                path: "a".into(),
                status: ToolStatus::Done,
            })
        };
        chat.append(Role::User, "joke?", true);
        assert!(!chat.receive(delta("\n"), true));
        chat.receive(delta("\nWhy?\n\nBeca"), true);
        chat.receive(delta("use."), true);
        chat.receive(tool(), true);
        chat.receive(tool(), true);
        chat.receive(delta("Done.\n"), true);
        chat.append(Role::User, "more", true);
        let rows: Vec<_> = chat
            .rows
            .iter()
            .map(|(_, text, first)| (text, first))
            .collect();
        assert_eq!(rows, [
            ("joke?", true),
            ("", false),
            ("Why?", true),
            ("", false),
            ("Because.", false),
            ("", false),
            ("read  a", true),
            ("read  a", true),
            ("", false),
            ("Done.", true),
            ("", false),
            ("more", true),
        ]);
    }

    #[test]
    fn bounded_rows_and_cancellation_keep_the_draft() {
        let mut chat = chat();
        chat.append(Role::Assistant, &"test\n".repeat(9000), true);
        assert_eq!(chat.rows.len(), 8192);
        let stop = CancellationToken::new();
        chat.state = State::Running {
            model: "fixture".into(),
            stop: stop.clone(),
            prompt: "first".into(),
            retry: None,
        };
        let mut draft = String::from("later");
        chat.cancel();
        assert!(stop.is_cancelled());
        assert!(!chat.submit(&mut draft));
        assert_eq!(draft, "later");
        chat.receive(Event::Finished(Err("Stopped".into())), false);
        assert!(!chat.busy());
    }
}
