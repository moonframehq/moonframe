//! Where each agent keeps its chats, and how one is read. These are the
//! agents' own files, not a published interface: whatever does not read as
//! expected is left out, never an error.

// keep-sorted start
mod claude;
mod codex;
mod copilot;
mod gemini;
mod opencode;
mod pi;
// keep-sorted end

use {
    crate::{elsewhere::Host, text},
    regex::bytes::Regex,
    std::{
        env, fs,
        path::{Path, PathBuf},
        sync::{Arc, atomic::AtomicBool},
        time::UNIX_EPOCH,
    },
};

/// Declares each agent once: its name for the `chat` provider, its name for
/// the user, the module that reads it, and its folder.
macro_rules! apps {
    ($($app:ident, $id:literal, $name:literal, $module:ident, $root:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum App { $($app,)* }

        impl App {
            pub(crate) fn id(self) -> &'static str {
                match self { $(Self::$app => $id,)* }
            }

            pub(crate) fn name(self) -> &'static str {
                match self { $(Self::$app => $name,)* }
            }

            pub(crate) fn of(id: &str) -> Option<Self> {
                match id { $($id => Some(Self::$app),)* _ => None }
            }
        }

        /// Where each agent keeps its chats, for the user whose home is `home`.
        pub(crate) fn roots(home: &Path) -> Vec<Root> {
            vec![$(Root { app: App::$app, dir: $root(home), host: None },)*]
        }

        /// Where the chats copied from `host` into the folder `dir` are.
        pub(crate) fn copied(dir: &Path, host: &Arc<Host>) -> Vec<Root> {
            let root = |app: App| {
                let dir = dir.join(app.id());
                let dir = if app == App::OpenCode { dir.join("opencode.db") } else { dir };
                Root { app, dir, host: Some(Arc::clone(host)) }
            };
            vec![$(root(App::$app),)*]
        }

        /// The chats in `root`, unopened, in any order.
        pub(crate) fn find(root: &Root) -> Vec<Found> {
            let mut found = match root.app { $(App::$app => $module::find(&root.dir),)* };
            for one in &mut found {
                one.host.clone_from(&root.host);
            }
            found
        }

        /// What the chat `one` is, unless it is not one to carry on.
        pub(crate) fn read(one: &Found) -> Option<Chat> {
            match one.app { $(App::$app => $module::read(one),)* }
        }

        /// The folder the user had the chat `one` in, or none for a script's
        /// or a sub-agent's. It keeps nothing of what was said, nor its title.
        pub(crate) fn cwd(one: &Found) -> Option<String> {
            match one.app { $(App::$app => $module::cwd(one),)* }
        }

        /// Calls `each` with what was said in the chat `one`, in order, until
        /// it answers false; with `look.lines`, at least all where those are.
        pub(crate) fn said(one: &Found, look: &Look, each: &mut Each<'_>) {
            let mut own = |user: bool, text: &str| {
                let text = if user { text::own(text) } else { Some(text.trim()) };
                text.is_none_or(|text| text.is_empty() || each(user, text))
            };
            match one.app { $(App::$app => $module::said(one, look, &mut own),)* }
        }
    };
}

apps! {
    // keep-sorted start
    Claude, "claude", "Claude Code", claude, |home| folder("CLAUDE_CONFIG_DIR", home, ".claude").join("projects");
    Codex, "codex", "Codex", codex, |home| folder("CODEX_HOME", home, ".codex").join("sessions");
    Copilot, "copilot", "Copilot", copilot, |home| folder("COPILOT_HOME", home, ".copilot").join("session-state");
    Gemini, "gemini", "Gemini", gemini, |home: &Path| home.join(".gemini/tmp");
    OpenCode, "opencode", "OpenCode", opencode, |home| folder("XDG_DATA_HOME", home, ".local/share").join("opencode/opencode.db");
    Pi, "pi", "Pi", pi, |home| folder("PI_CODING_AGENT_DIR", home, ".pi/agent").join("sessions");
    // keep-sorted end
}

pub(crate) struct Root {
    pub(crate) app: App,
    /// A folder, or a database.
    pub(crate) dir: PathBuf,
    /// The computer they were copied from, if that is another.
    pub(crate) host: Option<Arc<Host>>,
}

/// Hears one message, and whether the user wrote it; false for no more.
pub(crate) type Each<'a> = dyn FnMut(bool, &str) -> bool + 'a;

/// How a whole chat is read.
pub(crate) struct Look {
    /// Only the lines of its file with one of these matter.
    pub(crate) lines: Option<Regex>,
    pub(crate) stopped: Arc<AtomicBool>,
}

/// A chat found, before it is opened.
#[derive(Clone)]
pub(crate) struct Found {
    pub(crate) app: App,
    /// The file it is in.
    pub(crate) path: PathBuf,
    /// Its own among the agent's: the path, or a row's id.
    pub(crate) key: String,
    /// Unix milliseconds.
    pub(crate) updated: i64,
    /// The computer it was had on, if that is another.
    pub(crate) host: Option<Arc<Host>>,
}

/// Tells a chat from all others: two computers' may have the same key.
pub(crate) type Id = (App, Option<String>, String);

impl Found {
    pub(crate) fn id(&self) -> Id {
        let host = self.host.as_ref().map(|host| host.id.clone());
        (self.app, host, self.key.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chat {
    pub(crate) session: String,
    pub(crate) cwd: String,
    pub(crate) title: String,
    /// How the agent's last answer began.
    pub(crate) reply: Option<String>,
}

/// The folder the variable `name` gives, else `default` in the home folder.
fn folder(name: &str, home: &Path, default: &str) -> PathBuf {
    // Tests give a home of their own, whatever this computer sets.
    let set = if cfg!(test) {
        None
    } else {
        env::var_os(name)
    };
    set.map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(default))
}

/// Whether the agent has kept anything there.
pub(crate) fn any(root: &Root) -> bool {
    match fs::read_dir(&root.dir) {
        Ok(mut entries) => entries.any(|entry| {
            entry.is_ok_and(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        }),
        Err(_) => root.dir.is_file(),
    }
}

/// The files `depth` folders under `dir` whose name `wanted` takes. Links
/// are not followed.
fn files(app: App, dir: &Path, depth: usize, wanted: &dyn Fn(&str) -> bool) -> Vec<Found> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if depth > 0 {
            if kind.is_dir() {
                found.extend(files(app, &entry.path(), depth - 1, wanted));
            }
        } else if kind.is_file()
            && entry.file_name().to_str().is_some_and(wanted)
            && let Some(one) = file(app, entry.path())
        {
            found.push(one);
        }
    }
    found
}

fn file(app: App, path: PathBuf) -> Option<Found> {
    let changed = fs::metadata(&path).ok()?.modified().ok()?;
    let updated = changed.duration_since(UNIX_EPOCH).ok()?.as_millis();
    Some(Found {
        app,
        key: path.to_string_lossy().into_owned(),
        path,
        updated: i64::try_from(updated).ok()?,
        host: None,
    })
}
