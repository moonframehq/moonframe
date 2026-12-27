//! Which chat asks, and whether it may use a board.
//!
//! A chat may use the boards it made. For another chat's, the app asks the
//! user, once.

use {
    crate::desk::Desk,
    moonframe_connections::{Question, Who, shared},
    serde_json::json,
    std::{
        collections::{BTreeMap, BTreeSet},
        sync::{
            Arc, Condvar, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// Asks the user a question: true if they allow it. The flag is set when it
/// need not be asked any more.
pub(crate) type Ask =
    Box<dyn Fn(&Question, &Arc<AtomicBool>) -> Result<bool, String> + Send + Sync>;

pub(crate) struct Access {
    pub(crate) progress: crate::progress::Progress,
    ask: Ask,
    /// The app and its profile: chats of two apps may have one name.
    app: String,
    /// What is being asked, and the answer for whoever waits for the same.
    asking: Mutex<BTreeMap<(String, String), Asking>>,
    answered: Condvar,
    /// Chats whose answer in a thread the user is asked about: one each.
    confirming: Mutex<BTreeSet<String>>,
    /// How often each chat was gone: a yes to one that went since is void.
    gone: Mutex<BTreeMap<String, u64>>,
    /// Chats that are gone while the boards still say what they may use:
    /// they may use none until that is taken back.
    owed: Mutex<BTreeSet<String>>,
    /// The app is closing.
    over: Arc<AtomicBool>,
}

struct Asking {
    waiting: usize,
    answer: Option<Result<bool, String>>,
}

impl Access {
    pub(crate) fn new(app: &str, ask: Ask) -> Self {
        Self {
            progress: Default::default(),
            ask,
            app: app.to_owned(),
            asking: Mutex::default(),
            answered: Condvar::new(),
            confirming: Mutex::default(),
            gone: Mutex::default(),
            owed: Mutex::default(),
            over: Arc::default(),
        }
    }

    /// The chat that writes `window`, as boards know it.
    pub(crate) fn chat(&self, window: &str) -> String {
        format!("{}/{window}", self.app)
    }

    /// Takes back what is asked.
    pub(crate) fn close(&self) {
        self.progress.close();
        self.over.store(true, Ordering::SeqCst);
        shared().withdraw();
    }

    /// `chat` is gone, and may use no board, nor by a yes still to come.
    pub(crate) fn revoke(&self, desk: &Desk, chat: &str) -> Result<(), String> {
        let mut gone = self.gone.lock().unwrap_or_else(PoisonError::into_inner);
        *gone.entry(chat.to_owned()).or_default() += 1;
        let progress = self.progress.forget(chat);
        self.owed().insert(chat.to_owned());
        self.settle(desk, chat)?;
        progress
    }

    fn owed(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.owed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes back what a chat that is gone might use, if that failed before:
    /// an error while it still does.
    fn settle(&self, desk: &Desk, chat: &str) -> Result<(), String> {
        let mut owed = self.owed();
        if owed.contains(chat) {
            desk.done(&json!({ "ask": "revoke", "chat": chat }))?;
            owed.remove(chat);
        }
        Ok(())
    }

    /// How often `chat` was gone so far, for [`Self::enter_since`].
    pub(crate) fn went(&self, chat: &str) -> u64 {
        let gone = self.gone.lock().unwrap_or_else(PoisonError::into_inner);
        gone.get(chat).copied().unwrap_or_default()
    }

    /// Whether `chat` may use `board`, without asking the user.
    pub(crate) fn allowed(&self, desk: &Desk, chat: &str, board: &str) -> Result<bool, String> {
        self.settle(desk, chat)?;
        let open = desk.done(&json!({ "ask": "open", "chat": chat, "board": board }))?;
        Ok(open["allowed"] == true)
    }

    /// Does `then` once the user agrees to `question`, which something in the
    /// window of `chat` brought up; not if the chat went since `went`.
    pub(crate) fn confirm(
        &self,
        chat: &str,
        went: u64,
        question: &Question,
        then: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let confirming = || {
            self.confirming
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        if !confirming().insert(chat.to_owned()) {
            return Err("the app still asks you about another answer".to_owned());
        }
        let ended = || self.went(chat) != went;
        let answer = if ended() {
            Ok(true)
        } else {
            (self.ask)(question, &self.over)
        };
        confirming().remove(chat);
        if !answer? {
            return Err("you did not confirm it, so nothing was said".to_owned());
        }
        if ended() {
            return Err("that chat ended meanwhile".to_owned());
        }
        then()
    }

    /// Lets `chat` use `board` if the user agrees, whom it waits for: one
    /// question for all who ask for the same meanwhile.
    pub(crate) fn enter(&self, desk: &Desk, chat: &str, board: &str) -> Result<(), String> {
        self.enter_since(self.went(chat), desk, chat, board)
    }

    /// As [`Self::enter`], for a chat that asked when it `went` that often:
    /// once it is gone the user is not asked, and a yes is void.
    pub(crate) fn enter_since(
        &self,
        went: u64,
        desk: &Desk,
        chat: &str,
        board: &str,
    ) -> Result<(), String> {
        let ended = || "that chat ended meanwhile".to_owned();
        self.settle(desk, chat)?;
        let open = desk.done(&json!({ "ask": "open", "chat": chat, "board": board }))?;
        if open["allowed"] == true {
            return Ok(());
        }
        let key = (chat.to_owned(), board.to_owned());
        let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = if let Some(asked) = asking.get_mut(&key) {
            asked.waiting += 1;
            let mut asking = self
                .answered
                .wait_while(asking, |asking| {
                    asking.get(&key).is_some_and(|asked| asked.answer.is_none())
                })
                .unwrap_or_else(PoisonError::into_inner);
            let answer = asking.get(&key).and_then(|asked| asked.answer.clone());
            leave(&mut asking, &key);
            answer
        } else {
            asking.insert(key.clone(), Asking {
                waiting: 1,
                answer: None,
            });
            drop(asking);
            let title = open["title"].as_str().unwrap_or(board);
            let asked = if self.went(chat) == went {
                (self.ask)(&question(board, title), &self.over)
            } else {
                Err(ended())
            };
            let answer = asked.and_then(|yes| {
                if yes {
                    let gone = self.gone.lock().unwrap_or_else(PoisonError::into_inner);
                    if gone.get(chat).copied().unwrap_or_default() != went {
                        return Err(ended());
                    }
                    desk.done(&json!({ "ask": "allow", "chat": chat, "board": board }))?;
                }
                Ok(yes)
            });
            let mut asking = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(asked) = asking.get_mut(&key) {
                asked.answer = Some(answer.clone());
            }
            leave(&mut asking, &key);
            self.answered.notify_all();
            Some(answer)
        };
        match answer {
            Some(Ok(true)) => Ok(()),
            Some(Ok(false)) => Err("the user said no to this chat using that board".to_owned()),
            Some(Err(error)) => Err(error),
            None => Err("nobody answered".to_owned()),
        }
    }
}

fn leave(asking: &mut BTreeMap<(String, String), Asking>, key: &(String, String)) {
    if let Some(asked) = asking.get_mut(key) {
        asked.waiting -= 1;
        if asked.waiting == 0 {
            asking.remove(key);
        }
    }
}

fn question(board: &str, title: &str) -> Question {
    Question {
        service: "boards".to_owned(),
        id: board.to_owned(),
        kind: "board".to_owned(),
        title: format!("the board “{title}” in this chat"),
        icon: "workflow".to_owned(),
        color: None,
        what: format!("and change the board “{title}”, which another chat made"),
        promise: "It can change the board, and you can undo what you did on it.".to_owned(),
        who: Who::Agents,
    }
}
