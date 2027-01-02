//! Read-only session scrollback. Only the reader worker touches the source.
use {
    ratatui::crossterm::event::KeyCode,
    std::{
        collections::VecDeque,
        fs::File,
        io::{self, Cursor},
        path::PathBuf,
        sync::mpsc::{self, Sender, SyncSender},
        thread,
    },
};

use crate::{Message, panels::SESSIONS};

mod pager;
use pager::Pager;

#[derive(Clone, Copy, Debug)]
enum Move {
    // keep-sorted start
    End,
    Rows(isize),
    Start,
    // keep-sorted end
}

pub(super) struct Page {
    pub lines: Vec<String>,
    pub start: bool,
    pub end: bool,
}

struct Request {
    movement: Move,
    width: usize,
    height: usize,
}

#[derive(Default)]
pub(super) struct History {
    pub page: Option<io::Result<Page>>,
    pub open: bool,
    pub external: bool,
    worker: Option<Sender<Request>>,
    generation: u64,
    busy: bool,
    size: (usize, usize),
    pending: VecDeque<Request>,
}

impl History {
    pub fn close(&mut self) {
        self.generation += 1;
        self.open = false;
        self.worker = None;
        self.pending.clear();
        self.page = None;
        self.busy = false;
    }

    pub fn start(
        &mut self,
        tx: SyncSender<Message>,
        file: Option<PathBuf>,
        session: usize,
        size: (u16, u16),
        key: KeyCode,
    ) {
        self.close();
        self.external = file.is_some();
        self.open = true;
        let generation = self.generation;
        let (send, receive) = mpsc::channel::<Request>();
        self.worker = Some(send);
        thread::spawn(move || {
            let send = |result| tx.send(Message::History(generation, result)).is_ok();
            let mut reader = match source(file, session).and_then(Pager::new) {
                Ok(reader) => reader,
                Err(error) => {
                    send(Err(error));
                    return;
                },
            };
            for req in receive {
                if !send(reader.page(req.movement, req.width, req.height)) {
                    break;
                }
            }
        });
        self.navigate(key, size);
    }

    pub fn navigate(&mut self, key: KeyCode, (width, height): (u16, u16)) {
        use KeyCode::{Down, End, Home, PageDown, PageUp, Up};
        let height = height.saturating_sub(3).max(1) as usize;
        let step = height.saturating_sub(1).max(1) as isize;
        let movement = match key {
            Home => Move::Start,
            End => Move::End,
            PageUp => Move::Rows(-step),
            PageDown => Move::Rows(step),
            Up => Move::Rows(-1),
            Down => Move::Rows(1),
            _ => Move::Rows(0),
        };
        let request = Request {
            movement,
            width: width.saturating_sub(4).max(2) as usize,
            height,
        };
        if self.busy {
            // A newer jump replaces queued movement. Preserve direction changes:
            // end, down, up must finish one row above the end.
            if !matches!(movement, Move::Rows(_)) {
                self.pending.clear();
            } else if let Some(prev) = self.pending.back_mut()
                && let (Move::Rows(n), Move::Rows(delta)) = (&mut prev.movement, movement)
                && n.signum() == delta.signum()
                && prev.width == request.width
                && prev.height == request.height
            {
                *n = n.saturating_add(delta);
                return;
            }
            self.pending.push_back(request);
            return;
        }
        if self.size == (request.width, request.height)
            && let Some(Ok(page)) = &self.page
            && ((page.start && matches!(key, Home | Up | PageUp))
                || (page.end && matches!(key, End | Down | PageDown)))
        {
            return;
        }
        self.dispatch(request);
    }

    fn dispatch(&mut self, req: Request) {
        if let Some(worker) = &self.worker {
            self.size = (req.width, req.height);
            self.busy = worker.send(req).is_ok();
        }
    }

    pub fn accept(&mut self, generation: u64, page: io::Result<Page>) -> bool {
        if self.generation != generation || !self.open {
            return false;
        }
        self.busy = false;
        self.page = Some(page);
        if let Some(req) = self.pending.pop_front() {
            self.dispatch(req);
            return !self.busy;
        }
        true
    }
}

trait Input: io::Read + io::Seek {}
impl<T: io::Read + io::Seek> Input for T {}

fn source(file: Option<PathBuf>, session: usize) -> io::Result<Box<dyn Input>> {
    if let Some(path) = file {
        if !path.metadata()?.is_file() {
            return Err(io::Error::other("Expected a regular file"));
        }
        return Ok(Box::new(File::open(path)?));
    }
    let session = &SESSIONS[session];
    let mut text = String::new();
    if session.name == "Empty searches" {
        text.push_str("› Why is search slow when I clear the input?\n\nClearing the box sends a blank query to the provider.\nThat fetches every result before the list clears.\n\n");
    }
    text.push_str(&format!("› {}\n\n", session.preview[0]));
    if session.name == "Empty searches" {
        text.push_str("read   src/search.rs\nedit   src/search.rs  +1\n+ if query.trim().is_empty() { return vec![]; }\n\nrun    cargo test search\n");
        for test in [
            "empty", "spaces", "tabs", "unicode", "prefix", "suffix", "case", "literal",
        ] {
            text.push_str(&format!("test search::{test} ... ok\n"));
        }
        text.push_str("8 passed, 0 failed\n\n");
    }
    text.push_str(session.preview[1]);
    Ok(Box::new(Cursor::new(text.into_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_keys_leave_a_complete_page_idle_but_resize_reloads() {
        let (worker, requests) = mpsc::channel();
        let mut history = History {
            worker: Some(worker),
            open: true,
            size: (76, 17),
            page: Some(Ok(Page {
                lines: vec!["one".into()],
                start: true,
                end: true,
            })),
            ..Default::default()
        };
        for key in [
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Home,
            KeyCode::End,
        ] {
            history.navigate(key, (80, 20));
        }
        assert!(requests.try_recv().is_err());
        history.navigate(KeyCode::End, (81, 20));
        assert_eq!(requests.try_recv().unwrap().width, 77);
    }

    #[test]
    fn bursts_keep_direction_changes_and_discard_old_results() {
        let mut history = History::default();
        let (tx, rx) = mpsc::sync_channel(8);
        history.start(tx, None, 0, (80, 10), KeyCode::Home);
        for key in [KeyCode::End, KeyCode::Down, KeyCode::Up, KeyCode::Up] {
            history.navigate(key, (80, 10));
        }
        loop {
            let Message::History(generation, page) =
                rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap()
            else {
                panic!()
            };
            if history.accept(generation, page) {
                break;
            }
        }
        let page = history.page.as_ref().unwrap().as_ref().unwrap();
        assert!(!page.end);
        assert_eq!(page.lines.last().unwrap(), "8 passed, 0 failed");
        let prior = history.generation;
        history.close();
        assert!(!history.accept(prior, Err(io::Error::other("stale"))));
        assert!(history.page.is_none());
    }
}
