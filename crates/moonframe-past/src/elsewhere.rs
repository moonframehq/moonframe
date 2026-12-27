//! The chats the user had on their other computers. One is asked only once the
//! user says so, by a script that reads and prints (`tell.sh`). What was said
//! is copied here, without what tools answered, laid out as each agent keeps
//! it, so all that reads this computer's chats reads those too, also while the
//! other computer is off. A newer copy takes the place of the one before.

mod unpack;

use {
    crate::{
        apps::{self, App, Root},
        list,
    },
    moonframe_reach::{Computers, Fault, MARK, ScriptLimits},
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, HashMap, HashSet},
        fs::{self, File},
        io::{BufRead, BufReader, Read, Write},
        path::{Path, PathBuf},
        sync::{Arc, atomic::AtomicBool},
        time::Duration,
    },
};

const TELL: &str = include_str!("elsewhere/tell.sh");
/// The most one computer may send, compressed, in bytes.
const MOST: u64 = 512 << 20;
/// How long it may say nothing: it may have gigabytes to look through.
const IDLE: Duration = Duration::from_secs(180);
/// What says whose a copy is, beside it.
const ABOUT: &str = "about.json";

/// A computer chats were copied from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Host {
    pub(crate) id: String,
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
        Self {
            folder,
            computers: Computers::new(settings, settings["elsewhere"] == true),
            busy: HashSet::new(),
            failed: HashMap::new(),
        }
    }

    /// How many computers there are to ask.
    pub(crate) fn many(&self) -> usize {
        self.computers.list().len()
    }

    /// `{ hosts = { { id, name, state, chats?, agents?, at?, unread?, error? } } }`:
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
                for key in ["agents", "at", "chats", "unread"] {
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
        if self.busy.contains(id) {
            return Err("It is being copied from now.".to_owned());
        }
        self.failed.remove(id);
        clear(&place(&self.folder, id))
    }
}

impl Errand {
    /// Asks the computer, and keeps what it tells. It waits on the network.
    pub(crate) fn run(&self, stopped: &AtomicBool) -> Result<(), String> {
        let told = |fault: Fault| match fault {
            // What `tell.sh` can't do without is all it may miss.
            Fault::Missing => format!("{} has no gzip, which copying needs.", self.name),
            fault => fault.told(&self.name),
        };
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
            machine.stream(TELL, &file, limits, stopped).map_err(told)?;
            let answer = File::open(&packed).map_err(kept)?;
            let answer = after_mark(answer).map_err(kept)?;
            let said = unpack::unpack(answer, &half, stopped)
                .map_err(|why| format!("{}: {why}", self.name))?;
            fs::remove_file(&packed).map_err(kept)?;
            let about = self.about(&half, &said).to_string();
            let mut file = File::create_new(half.join(ABOUT)).map_err(kept)?;
            file.write_all(about.as_bytes()).map_err(kept)?;
            clear(&to)?;
            fs::rename(&half, &to).map_err(kept)
        })();
        if done.is_err() {
            // What it told is not left behind.
            let _ = clear(&half);
        }
        done
    }

    fn about(&self, dir: &Path, said: &unpack::Told) -> Value {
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
        let unread: Vec<&str> = said.unread.iter().map(|app: &App| app.name()).collect();
        json!({
            "id": self.id, "name": self.name, "home": said.home, "chats": chats,
            "agents": agents, "unread": unread,
            "at": chrono::Utc::now().timestamp_millis(),
        })
    }
}

/// The folder for the computer `id`, whatever is in that.
fn place(folder: &Path, id: &str) -> PathBuf {
    let mut name = String::from("host-");
    for byte in id.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            name.push(char::from(byte));
        } else {
            // Some disks take `A` for `a`.
            name.push_str(&format!("_{byte:02x}"));
        }
    }
    folder.join(name)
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
