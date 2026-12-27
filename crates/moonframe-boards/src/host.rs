//! The app that keeps the boards. It makes one change at a time, and answers
//! this app and the user's others alike: a question is JSON either way, so
//! that another computer could ask the same.

use {
    crate::{
        board::{Board, Change, Drafted, Made, Op, Refused, is_id},
        store::Store,
        threads::Note,
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, VecDeque},
        sync::{Condvar, Mutex, MutexGuard, PoisonError},
    },
};

/// Changes of others a writer is told of.
const NEWS: usize = 40;
/// Boards kept.
const MOST: usize = 1_000;
/// Bytes the boards in memory may take, as JSON: past them those used
/// longest ago are in the file alone.
const MOST_HELD: usize = 32 * 1024 * 1024;
/// Waits told to end that did not hear it yet.
const WAKES: usize = 256;
/// The longest title.
const TITLE: usize = 80;

#[derive(Debug, Deserialize)]
#[serde(tag = "ask", rename_all = "lowercase", deny_unknown_fields)]
enum Asked {
    // keep-sorted start block=yes
    /// `chat` may use the board from now on.
    Allow {
        chat: String,
        board: String,
    },
    Change {
        board: String,
        id: String,
        by: String,
        #[serde(default)]
        seen: u64,
        ops: Vec<Op>,
    },
    /// The boards there are, and which `chat` may use.
    List {
        chat: String,
    },
    Make {
        title: String,
        kind: String,
        chat: String,
    },
    /// Something said about shapes of the board.
    Note {
        board: String,
        id: String,
        by: String,
        note: Note,
    },
    /// What the board is called, and whether `chat` may use it.
    Open {
        chat: String,
        board: String,
    },
    /// All of it, or what changed after `since`.
    Read {
        board: String,
        since: Option<u64>,
    },
    Remove {
        board: String,
    },
    Revoke {
        chat: String,
    },
    /// Takes back `by`'s last change; with `again`, the other way.
    Undo {
        board: String,
        id: String,
        by: String,
        #[serde(default)]
        again: bool,
    },
    /// A window shows it: its number among those that did.
    View {
        board: String,
    },
    /// Answered as [`Self::Read`] is, once there is something newer.
    Wait {
        board: String,
        since: u64,
        /// What [`Self::Wake`] names it by.
        token: Option<String>,
    },
    /// Whoever waits with that token waits no more.
    Wake {
        token: String,
    },
    // keep-sorted end
}

pub(crate) struct Host {
    kept: Mutex<Kept>,
    /// Told of each change, and of the end.
    moved: Condvar,
}

#[derive(Default)]
struct Kept {
    /// None once it is over.
    store: Option<Store>,
    /// Those used lately, and when.
    boards: BTreeMap<String, (u64, Board)>,
    /// Counts the uses.
    uses: u64,
    /// Another number once anything changed.
    told: u64,
    /// Waits to end: one may be told so before it began.
    wakes: VecDeque<String>,
}

impl Host {
    pub(crate) fn new(store: Store) -> Self {
        Self {
            kept: Mutex::new(Kept {
                store: Some(store),
                ..Kept::default()
            }),
            moved: Condvar::new(),
        }
    }

    /// Ends it: whoever waits is told, and another app may keep the boards.
    pub(crate) fn close(&self) {
        *self.lock() = Kept::default();
        self.moved.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Answers a question; none once it is over.
    pub(crate) fn answer(&self, asked: &Value) -> Option<Value> {
        let asked = match Asked::deserialize(asked) {
            Ok(asked) => asked,
            Err(error) => return Some(json!({ "error": error.to_string() })),
        };
        let mut kept = self.lock();
        if let Asked::Wait {
            board,
            since,
            token,
        } = &asked
        {
            kept = self
                .moved
                .wait_while(kept, |kept| {
                    kept.store.is_some()
                        && !kept.woken(token.as_deref())
                        && kept
                            .revision(board)
                            .is_ok_and(|revision| revision == Some(*since))
                })
                .unwrap_or_else(PoisonError::into_inner);
        }
        kept.store.as_ref()?;
        let before = kept.told;
        let answer = kept.answer(asked).unwrap_or_else(|refused| refused.json());
        kept.let_go(MOST_HELD);
        if kept.told != before {
            self.moved.notify_all();
        }
        Some(answer)
    }
}

impl Kept {
    /// Whether the wait with that token is to end, which is said once.
    fn woken(&mut self, token: Option<&str>) -> bool {
        let at = self
            .wakes
            .iter()
            .position(|wake| Some(wake.as_str()) == token);
        at.and_then(|at| self.wakes.remove(at)).is_some()
    }

    fn store(&mut self) -> Result<&mut Store, Refused> {
        self.store
            .as_mut()
            .ok_or_else(|| "the app is closing".to_owned().into())
    }

    fn board(&mut self, id: &str) -> Result<&mut Board, Refused> {
        if !self.boards.contains_key(id)
            && let Some(board) = self.store()?.read(id)?
        {
            self.boards.insert(id.to_owned(), (0, board));
        }
        self.uses += 1;
        let Some((used, board)) = self.boards.get_mut(id) else {
            return Err(format!("there is no board `{id}`").into());
        };
        *used = self.uses;
        Ok(board)
    }

    /// The board's revision, for those who wait: it is not read for that.
    fn revision(&mut self, id: &str) -> Result<Option<u64>, Refused> {
        if let Some((_, board)) = self.boards.get(id) {
            return Ok(Some(board.revision()));
        }
        Ok(self.store()?.revision(id)?)
    }

    /// Drops the boards used longest ago past `most` bytes, but not the last
    /// one used: each is read again when it is asked for.
    fn let_go(&mut self, most: usize) {
        let mut held: usize = self.boards.values().map(|(_, board)| board.size()).sum();
        while held > most && self.boards.len() > 1 {
            let oldest = self.boards.iter().min_by_key(|(_, (used, _))| *used);
            let Some(id) = oldest.map(|(id, _)| id.clone()) else {
                return;
            };
            if let Some((_, board)) = self.boards.remove(&id) {
                held -= board.size();
            }
        }
    }

    fn answer(&mut self, asked: Asked) -> Result<Value, Refused> {
        Ok(match asked {
            Asked::Allow { chat, board } => {
                self.board(&board)?;
                self.store()?.allow(&chat, &board)?;
                json!({})
            },
            Asked::Change {
                board,
                id,
                by,
                seen,
                ops,
            } => {
                let change = Change { id, by, seen, ops };
                let made = self.make(&board, |board| board.draft(&change))?;
                let board = self.board(&board)?;
                let news = board.news(&change.by, seen, NEWS);
                let threads = board.threads.news(&change.by, seen);
                json!({ "revision": made.revision, "new": made.new, "news": news, "threads": threads })
            },
            Asked::List { chat } => json!({ "boards": self.store()?.list(&chat)? }),
            Asked::Make { title, kind, chat } => {
                let title = title.trim();
                if title.is_empty() || title.len() > TITLE || title.contains(char::is_control) {
                    return Err(format!("a title is one line of up to {TITLE} bytes").into());
                }
                if kind != crate::diagram::KIND {
                    return Err(format!("there are no boards of kind `{kind}`: use diagram").into());
                }
                let store = self.store()?;
                if store.list("")?.len() >= MOST {
                    return Err(format!("{MOST} boards are kept, the most there can be").into());
                }
                let mut id = slug(title);
                for number in 2.. {
                    if !store.has(&id)? {
                        break;
                    }
                    id = format!("{}-{number}", slug(title));
                }
                store.make(&Board::new(&id, title, &kind), &chat)?;
                json!({ "board": id })
            },
            Asked::Note {
                board,
                id,
                by,
                note,
            } => self.note(&board, &by, &id, note)?,
            Asked::Open { chat, board } => {
                let title = self.board(&board)?.title.clone();
                json!({ "title": title, "allowed": self.store()?.allowed(&chat, &board)? })
            },
            Asked::Read { board, since } => self.board(&board)?.read(since),
            Asked::Remove { board } => {
                self.board(&board)?;
                self.store()?.remove(&board)?;
                self.boards.remove(&board);
                self.told += 1;
                json!({})
            },
            Asked::Revoke { chat } => {
                self.store()?.revoke(&chat)?;
                json!({})
            },
            Asked::Undo {
                board,
                id,
                by,
                again,
            } => {
                let made = self.make(&board, |board| board.undo(&by, &id, again))?;
                json!({ "revision": made.revision, "new": made.new })
            },
            Asked::View { board } => {
                self.board(&board)?;
                json!({ "view": self.store()?.view(&board)? })
            },
            Asked::Wait { board, since, .. } => self.board(&board)?.read(Some(since)),
            Asked::Wake { token } => {
                if self.wakes.len() >= WAKES {
                    self.wakes.pop_front();
                }
                self.wakes.push_back(token);
                self.told += 1;
                json!({})
            },
        })
    }

    /// Says something in the file, then here.
    fn note(&mut self, id: &str, by: &str, sent: &str, note: Note) -> Result<Value, Refused> {
        let board = self.board(id)?;
        let noted = board.threads.draft(board, by, sent, note)?;
        let (thread, revision) = (noted.thread.shown(), board.revision());
        if !noted.new {
            return Ok(json!({ "revision": revision, "thread": thread }));
        }
        self.store()?.note(id, revision + 1, &noted)?;
        self.board(id)?.note(noted);
        self.told += 1;
        Ok(json!({ "revision": revision + 1, "thread": thread }))
    }

    /// Makes a change in the file, then here: one the file did not take is
    /// taken back.
    fn make(
        &mut self,
        id: &str,
        draft: impl FnOnce(&mut Board) -> Result<Drafted, Refused>,
    ) -> Result<Made, Refused> {
        self.board(id)?;
        let (Some((_, board)), Some(store)) = (self.boards.get_mut(id), self.store.as_mut()) else {
            return Err("the app is closing".to_owned().into());
        };
        let draft = match draft(board)? {
            Drafted::Again(made) => return Ok(made),
            Drafted::New(draft) => draft,
        };
        if let Err(error) = store.write(id, &draft) {
            board.back(draft);
            return Err(error.into());
        }
        let made = draft.made();
        self.told += u64::from(made.new);
        let (log, items) = board.keep(draft);
        // Kept a while longer, it does no harm.
        if let Err(error) = store.drop_old(board, log, &items) {
            tracing::warn!("boards: {error}");
        }
        Ok(made)
    }
}

/// An id made of a title.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    for letter in title.chars().take(48) {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    if is_id(slug) {
        slug.to_owned()
    } else {
        "board".to_owned()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
