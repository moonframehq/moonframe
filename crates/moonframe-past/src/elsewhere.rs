//! The chats the user had on their other computers. One is asked only once the
//! user says so, by a script that reads and prints (`tell.py`). What was said
//! is copied here, without what tools answered, laid out as each agent keeps
//! it, so all that reads this computer's chats reads those too, also while the
//! other computer is off. A newer copy takes the place of the one before.

mod unpack;

use {
    crate::{
        apps::{self, Root},
        list,
    },
    moonframe_reach::{Computers, Fault, MARK, NO_PROGRAM, ScriptLimits, shell_quote},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, HashMap, HashSet},
        fs::{self, File, TryLockError},
        io::{BufRead, BufReader, Read, Write},
        path::{Path, PathBuf},
        sync::{Arc, atomic::AtomicBool},
        time::Duration,
    },
};

const TELL: &str = include_str!("elsewhere/tell.py");
/// The most one computer may send, compressed, in bytes.
const MOST: u64 = 512 << 20;
/// How long it may say nothing: it may have gigabytes to look through.
const IDLE: Duration = Duration::from_secs(180);
/// What says whose a copy is, beside it.
const ABOUT: &str = "about.json";
/// How the copy before ends its name while a new one takes its place.
const OLD: &str = "old";

/// A computer chats were copied from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) id: String,
    /// Its id in letters that are plain in a file's name and a chat's id.
    pub(crate) key: String,
    pub(crate) name: String,
    /// The user's home folder there.
    pub(crate) home: String,
}

pub(crate) struct Elsewhere {
    /// The folder with a copy for each computer.
    folder: PathBuf,
    computers: Computers,
    busy: HashSet<String>,
    failed: HashMap<String, String>,
}

/// What copying from one needs, on a thread of its own.
pub(crate) struct Errand {
    pub(crate) id: String,
    name: String,
    folder: PathBuf,
    computers: Computers,
}

impl Elsewhere {
    pub(crate) fn new(folder: PathBuf, settings: &Value) -> Self {
        let new = Self {
            folder,
            computers: Computers::new(settings, settings["elsewhere"] == true),
            busy: HashSet::new(),
            failed: HashMap::new(),
        };
        new.mend();
        new
    }

    /// Puts back the copies an app that died had moved away.
    fn mend(&self) {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for old in entries.map(|entry| entry.path()) {
            if old.extension().is_some_and(|kind| kind == OLD)
                && let Ok(about) = fs::read(old.join(ABOUT))
                && let Ok(about) = serde_json::from_slice::<Value>(&about)
                && let Some(id) = about["id"].as_str()
            {
                // Another app may be at it: then it is none of ours.
                let _ = only(&self.folder, id);
            }
        }
    }

    /// How many computers there are to ask.
    pub(crate) fn many(&self) -> usize {
        self.computers.list().len()
    }

    /// `{ hosts = { { id, name, state, chats?, agents?, at?, error? } } }`:
    /// each computer, and those copied from that are no longer known.
    pub(crate) fn hosts(&self) -> Value {
        let mut known = self.computers.list();
        let copies = self.copies();
        for copy in copies.values() {
            let id = copy["id"].as_str().unwrap_or_default();
            if !known.iter().any(|(known, _)| known == id) {
                let name = copy["name"].as_str().unwrap_or(id);
                known.push((id.to_owned(), name.to_owned()));
            }
        }
        let hosts = known.into_iter().map(|(id, name)| {
            let mut host = json!({ "id": id, "name": name, "state": "new" });
            if let Some(copy) = copies.get(&id) {
                host["state"] = json!("copied");
                for key in ["agents", "at", "chats"] {
                    host[key] = copy[key].clone();
                }
                let now = chrono::Utc::now().timestamp_millis();
                host["age"] = json!(list::age(copy["at"].as_i64().unwrap_or(now), now));
            }
            if let Some(why) = self.failed.get(&id) {
                host["error"] = json!(why);
            }
            if self.busy.contains(&id) {
                host["state"] = json!("copying");
            }
            host
        });
        json!({ "hosts": hosts.collect::<Vec<_>>() })
    }

    /// What each copy says of itself, by its computer's id.
    fn copies(&self) -> BTreeMap<String, Value> {
        let entries = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let about = entries.filter_map(|entry| {
            let about = fs::read(entry.path().join(ABOUT)).ok()?;
            let about: Value = serde_json::from_slice(&about).ok()?;
            let id = about["id"].as_str()?.to_owned();
            // One left half done has another name than its computer's.
            (entry.path() == place(&self.folder, &id)).then_some((id, about))
        });
        about.collect()
    }

    /// Where the chats copied are.
    pub(crate) fn roots(&self) -> Vec<Root> {
        let copies = self.copies();
        let roots = copies.iter().map(|(id, about)| {
            let text = |key: &str| about[key].as_str().unwrap_or_default().to_owned();
            let host = Arc::new(Host {
                id: id.clone(),
                key: key(id),
                name: text("name"),
                home: text("home"),
            });
            apps::copied(&place(&self.folder, id), &host)
        });
        roots.flatten().collect()
    }

    /// Begins to copy from the computer `id`.
    pub(crate) fn begin(&mut self, id: &str) -> Result<Errand, String> {
        let known = self
            .computers
            .list()
            .into_iter()
            .find(|(known, _)| known == id);
        let (id, name) = known.ok_or("There is no such computer any more.")?;
        if !self.busy.insert(id.clone()) {
            return Err(format!("{name} is being copied from already."));
        }
        self.failed.remove(&id);
        Ok(Errand {
            id,
            name,
            folder: self.folder.clone(),
            computers: self.computers.clone(),
        })
    }

    pub(crate) fn ended(&mut self, id: &str, how: &Result<(), String>) {
        self.busy.remove(id);
        if let Err(why) = how {
            self.failed.insert(id.to_owned(), why.clone());
        }
    }

    /// Deletes what was copied from the computer `id`.
    pub(crate) fn forget(&mut self, id: &str) -> Result<(), String> {
        let _only = only(&self.folder, id)?;
        self.failed.remove(id);
        clear(&place(&self.folder, id))
    }
}

impl Errand {
    /// Asks the computer, and keeps what it tells. It waits on the network.
    pub(crate) fn run(&self, stopped: &AtomicBool) -> Result<(), String> {
        let told = |fault: Fault| match fault {
            Fault::Missing => format!("{} has no Python 3, which copying needs.", self.name),
            fault => fault.told(&self.name),
        };
        // Another of the user's apps may copy from it too.
        let _only = only(&self.folder, &self.id)?;
        let machine = self.computers.machine(&self.id).map_err(told)?;
        let kept = |error: std::io::Error| format!("The copy could not be written: {error}");
        let to = place(&self.folder, &self.id);
        let half = to.with_extension("new");
        clear(&half)?;
        private(&half).map_err(kept)?;
        let done = (|| {
            let packed = half.join("told");
            let file = File::create_new(&packed).map_err(kept)?;
            let limits = ScriptLimits {
                output: MOST,
                idle: IDLE,
            };
            // The user asked: it is tried whatever went wrong before.
            machine.try_anew();
            machine
                .stream(&script(), &file, limits, stopped)
                .map_err(told)?;
            let answer = File::open(&packed).map_err(kept)?;
            let answer = after_mark(answer).map_err(kept)?;
            let home = unpack::unpack(answer, &half, stopped)
                .map_err(|why| format!("{}: {why}", self.name))?;
            fs::remove_file(&packed).map_err(kept)?;
            let about = self.about(&half, &home).to_string();
            let mut file = File::create_new(half.join(ABOUT)).map_err(kept)?;
            file.write_all(about.as_bytes()).map_err(kept)?;
            swap(&half, &to).map_err(kept)?;
            // The new one is in its place: this is only what is left over.
            let _ = clear(&to.with_extension(OLD));
            Ok(())
        })();
        if done.is_err() {
            // What it told is not left behind.
            let _ = clear(&half);
        }
        done
    }

    fn about(&self, dir: &Path, home: &str) -> Value {
        let mut chats = 0;
        let mut agents: Vec<&str> = Vec::new();
        for root in apps::copied(dir, &Arc::default()) {
            let found = apps::find(&root);
            let shown = found
                .iter()
                .filter(|one| list::shown(one).is_some())
                .count();
            if shown > 0 {
                agents.push(root.app.name());
            }
            chats += shown;
        }
        json!({
            "id": self.id, "name": self.name, "home": home, "chats": chats,
            "agents": agents,
            "at": chrono::Utc::now().timestamp_millis(),
        })
    }
}

/// What runs `tell.py` there. An app's `python3` on a Mac without Apple's tools
/// would ask to install them, so that one is passed over.
fn script() -> String {
    format!(
        "for python in python3 /opt/homebrew/bin/python3 /usr/local/bin/python3; do
  python=\"$(command -v \"$python\")\" || continue
  if [ \"$python\" = /usr/bin/python3 ] && [ \"$(uname)\" = Darwin ]; then
    xcode-select -p >/dev/null 2>&1 || continue
  fi
  exec \"$python\" -I -c {}
done
exit {NO_PROGRAM}
",
        shell_quote(TELL)
    )
}

/// `id` in small letters, digits, `-` and `_`.
fn key(id: &str) -> String {
    let mut key = String::new();
    for byte in id.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            key.push(char::from(byte));
        } else {
            // Some disks take `A` for `a`.
            key.push_str(&format!("_{byte:02x}"));
        }
    }
    key
}

/// The folder for the computer `id`.
fn place(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("host-{}", key(id)))
}

/// Held while the copy of the computer `id` changes: the user's apps share it.
/// It ends with the file, also when the app dies.
fn only(folder: &Path, id: &str) -> Result<File, String> {
    let kept = |error: std::io::Error| format!("The copy could not be changed: {error}");
    private(folder).map_err(kept)?;
    let to = place(folder, id);
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    let lock = options.open(to.with_extension("lock")).map_err(kept)?;
    match lock.try_lock() {
        Ok(()) => {},
        Err(TryLockError::WouldBlock) => {
            return Err("It is being copied from now.".to_owned());
        },
        Err(TryLockError::Error(error)) => return Err(kept(error)),
    }
    // An app that died between the two moves of a swap left it so.
    let old = to.with_extension(OLD);
    if old.exists() {
        if to.exists() {
            clear(&old)?;
        } else {
            fs::rename(&old, &to).map_err(kept)?;
        }
    }
    Ok(lock)
}

/// Puts the folder `new` in place of `to`, which stays unless that worked.
fn swap(new: &Path, to: &Path) -> std::io::Result<()> {
    if !to.exists() {
        return fs::rename(new, to);
    }
    let old = to.with_extension(OLD);
    fs::rename(to, &old)?;
    fs::rename(new, to).inspect_err(|_| {
        let _ = fs::rename(&old, to);
    })
}

fn clear(folder: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("The copy could not be deleted: {error}"))
        },
        _ => Ok(()),
    }
}

/// Makes `folder`, which only the user may look into.
fn private(folder: &Path) -> std::io::Result<()> {
    let mut make = fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)
}

/// What follows the line [`MARK`]: a login shell may say anything first.
fn after_mark(told: File) -> std::io::Result<impl Read> {
    let mut told = BufReader::new(told);
    let mut line = Vec::new();
    // Compressed, there may be no line's end for long.
    for _ in 0..1000 {
        line.clear();
        (&mut told).take(64 << 10).read_until(b'\n', &mut line)?;
        if line.strip_suffix(b"\n") == Some(MARK.as_bytes()) {
            break;
        }
    }
    Ok(told)
}
