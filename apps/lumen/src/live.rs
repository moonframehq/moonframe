//! The UI owns only display rows. The worker owns the provider and private history.
use std::{
    collections::VecDeque,
    sync::mpsc::{self, SyncSender},
    thread,
};

use ratatui::crossterm::event::KeyCode;
use tokio::sync::oneshot;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::{
    Message,
    backend::{Config, Session, Update},
};

struct Request {
    prompt: String,
    stop: oneshot::Receiver<()>,
}

pub(super) enum Event {
    Ready,
    Update(Update),
    Finished(Result<String, String>),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Role {
    Assistant,
    Error,
    Tool,
    User,
}

pub(super) struct Chat {
    requests: SyncSender<Request>,
    stop: Option<oneshot::Sender<()>>,
    pub ready: bool,
    pub model: String,
    pub access: &'static str,
    pub destination: String,
    pub rows: VecDeque<(Role, String, bool)>,
    width: usize,
    pub scroll: usize,
    bytes: usize,
    running: bool,
    streamed: bool,
}

fn worker(
    config: Config,
    tx: SyncSender<Message>,
    rx: mpsc::Receiver<Request>,
) -> crate::backend::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut session = Session::open(config)?;
    let send = |event| tx.send(Message::Live(event)).is_ok();
    if !send(Event::Ready) {
        return Ok(());
    }
    for request in rx {
        let result = runtime.block_on(async {
            tokio::select! {
                result = session.turn(request.prompt, |event| { send(Event::Update(event)); }) => result.map_err(|e| e.to_string()),
                _ = request.stop => Err("Stopped · a file operation may still finish".to_owned()),
            }
        });
        if !send(Event::Finished(result)) {
            break;
        }
    }
    Ok(())
}

impl Chat {
    pub fn start(config: Config, tx: SyncSender<Message>) -> Self {
        let (requests, rx) = mpsc::sync_channel(1);
        let chat = Self {
            requests,
            stop: None,
            ready: false,
            model: clean(&config.model),
            destination: url::Url::parse(&config.base)
                .map(|url| url.origin().ascii_serialization())
                .unwrap_or_default(),
            access: if config.create {
                "Read + create"
            } else if config.workspace.is_some() {
                "Read only"
            } else {
                "No tools"
            },
            rows: VecDeque::new(),
            scroll: 0,
            width: 80,
            bytes: 0,
            running: false,
            streamed: false,
        };
        thread::spawn(move || {
            if let Err(err) = worker(config, tx.clone(), rx) {
                let _ = tx.send(Message::Live(Event::Finished(Err(err.to_string()))));
            }
        });
        chat
    }

    pub fn busy(&self) -> bool {
        self.running
    }

    pub fn navigate(&mut self, code: KeyCode, height: u16) -> bool {
        let page = usize::from(height.saturating_sub(9).max(1));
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
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }

    pub fn submit(&mut self, draft: &mut String) -> bool {
        if !self.ready || self.busy() || draft.trim().is_empty() {
            return false;
        }
        let (stop, rx) = oneshot::channel();
        if self
            .requests
            .try_send(Request {
                prompt: draft.clone(),
                stop: rx,
            })
            .is_err()
        {
            self.append(Role::Error, "Worker unavailable. Restart lm.", true);
            return true;
        }
        self.running = true;
        self.stop = Some(stop);
        self.scroll = 0;
        self.streamed = false;
        self.append(Role::User, draft, true);
        draft.clear();
        true
    }

    pub fn receive(&mut self, event: Event) {
        match event {
            Event::Ready => self.ready = true,
            Event::Update(Update::Delta { text }) => {
                self.append(Role::Assistant, &text, !self.streamed);
                self.streamed = true;
            },
            Event::Update(Update::Tool {
                name,
                path,
                success,
            }) => {
                self.append(
                    if success {
                        Role::Tool
                    } else {
                        Role::Error
                    },
                    &format!("{name}  {path}"),
                    true,
                );
                self.streamed = false;
            },
            Event::Finished(result) => {
                self.running = false;
                self.stop = None;
                match result {
                    Ok(text) if !self.streamed && !text.is_empty() => {
                        self.append(Role::Assistant, &text, true)
                    },
                    Err(err) => self.append(Role::Error, &err, true),
                    _ => {},
                }
            },
        }
    }

    pub fn resize(&mut self, columns: u16) {
        let width = usize::from(columns.saturating_sub(6).max(1));
        if self.width == width {
            return;
        }
        if columns < 40 {
            return;
        }
        self.width = width;
        // Each logical line keeps its original text so widening restores long lines.
        let rows = std::mem::take(&mut self.rows);
        let scroll = self.scroll;
        self.scroll = 0;
        self.bytes = 0;
        for (role, text, start) in rows {
            self.append(role, &text, start);
        }
        self.scroll = scroll.min(self.rows.len().saturating_sub(1));
    }

    fn append(&mut self, role: Role, text: &str, start: bool) {
        let text = clean(text);
        let previous = self.rows.len();
        for (index, part) in text.split('\n').enumerate() {
            if start || index > 0 || self.rows.is_empty() {
                self.rows.push_back((role, String::new(), true));
            }
            let mut used = self.rows.back().unwrap().1.width();
            for grapheme in part.graphemes(true) {
                let width = grapheme.width();
                if used + width > self.width && used > 0 {
                    self.rows.push_back((role, String::new(), false));
                    used = 0;
                }
                self.rows.back_mut().unwrap().1.push_str(grapheme);
                self.bytes += grapheme.len();
                used += width;
            }
        }
        if self.scroll != 0 {
            self.scroll += self.rows.len() - previous;
        }
        while self.rows.len() > 8192 || self.bytes > 2 * 1024 * 1024 {
            self.bytes -= self.rows.pop_front().unwrap().1.len();
        }
        self.scroll = self.scroll.min(self.rows.len().saturating_sub(1));
    }
}

fn clean(text: &str) -> String {
    text.chars()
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
        chat.resize(40);
        let text = "界".repeat(30);
        chat.append(Role::Assistant, &text, true);
        assert_eq!(chat.rows.len(), 2);
        chat.resize(90);
        assert_eq!(chat.rows[0].1, text);
        chat.append(Role::Assistant, "\n\nsecond", false);
        chat.scroll = 1;
        chat.append(Role::Assistant, "\nthird\x1b", false);
        assert_eq!(chat.scroll, 2);
        assert_eq!(chat.rows.back().unwrap().1, "third");
        chat.resize(40);
        assert_eq!(chat.rows[2].1, "");
        assert_eq!(chat.rows[3].1, "second");
    }

    #[test]
    fn bounded_rows_and_cancellation_keep_the_draft() {
        let mut chat = chat();
        chat.append(Role::Assistant, &"test\n".repeat(9000), true);
        assert_eq!(chat.rows.len(), 8192);
        let (tx, mut rx) = oneshot::channel();
        chat.stop = Some(tx);
        chat.running = true;
        chat.ready = true;
        let mut draft = String::from("later");
        chat.cancel();
        assert!(rx.try_recv().is_ok());
        assert!(!chat.submit(&mut draft));
        assert_eq!(draft, "later");
        chat.receive(Event::Finished(Err("Stopped".into())));
        assert!(!chat.busy());
    }
}
