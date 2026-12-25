//! Which chat asks, and whether it may use a board.
//!
//! A chat may use the boards it made. For another chat's, the app asks the
//! user, once.

use {
    crate::desk::Desk,
    moonframe_connections::{Question, Who, shared},
    serde_json::json,
    sha2::{Digest as _, Sha256},
    std::{
        collections::BTreeMap,
        io::Write as _,
        path::{Path, PathBuf},
        sync::{
            Arc, Condvar, Mutex, PoisonError,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
    },
};

/// Asks the user a question: true if they allow it. The flag is set when it
/// need not be asked any more.
pub(crate) type Ask =
    Box<dyn Fn(&Question, &Arc<AtomicBool>) -> Result<bool, String> + Send + Sync>;

pub(crate) struct Access {
    ask: Ask,
    /// The app and its profile: chats of two apps may have one name.
    app: String,
    /// What is being asked, and the answer for whoever waits for the same.
    asking: Mutex<BTreeMap<(String, String), Asking>>,
    answered: Condvar,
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
            ask,
            app: app.to_owned(),
            asking: Mutex::default(),
            answered: Condvar::new(),
            over: Arc::default(),
        }
    }

    /// The chat that writes `window`, as boards know it.
    pub(crate) fn chat(&self, window: &str) -> String {
        format!("{}/{window}", self.app)
    }

    /// Takes back what is asked.
    pub(crate) fn close(&self) {
        self.over.store(true, Ordering::SeqCst);
        shared().withdraw();
    }

    /// Whether `chat` may use `board`, without asking the user.
    pub(crate) fn allowed(desk: &Desk, chat: &str, board: &str) -> Result<bool, String> {
        let open = desk.done(&json!({ "ask": "open", "chat": chat, "board": board }))?;
        Ok(open["allowed"] == true)
    }

    /// Lets `chat` use `board` if the user agrees, whom it waits for: one
    /// question for all who ask for the same meanwhile.
    pub(crate) fn enter(&self, desk: &Desk, chat: &str, board: &str) -> Result<(), String> {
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
            let answer = (self.ask)(&question(board, title), &self.over).and_then(|yes| {
                if yes {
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

// Passes ---------------------------------------------------------------------

/// What a chat's tools show to speak for `window`, made from the app's
/// secret, so that an agent can't work out another chat's.
pub(crate) fn pass(secret: &str, window: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(secret.as_bytes());
    digest.update([0]);
    digest.update(window.as_bytes());
    hex(&digest.finalize()[..16])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The app's secret, the same at each launch, as chats outlive the app.
pub(crate) fn secret(file: &Path) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("{}: {error}", file.display());
    match std::fs::read_to_string(file) {
        Ok(secret) if secret.len() == 64 => return Ok(secret),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(failed(error)),
        _ => {},
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    write_private(file, &hex(&bytes)).map_err(failed)?;
    // Another window's app may have written one at the same time.
    std::fs::read_to_string(file).map_err(failed)
}

/// Writes `text` where only the user reads it, from its first byte on, and
/// whole: another may be reading the one there.
pub(crate) fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let part: PathBuf = path.with_extension(format!(
        "{}-{}.part",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let written = options
        .open(&part)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}
