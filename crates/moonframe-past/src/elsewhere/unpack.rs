//! What another computer told (`tell.py`), kept here as its agents keep their
//! chats there. That computer is not trusted: it says which files there are,
//! never where they go, and how much it may bring is bounded.

use {
    crate::apps::App,
    flate2::read::GzDecoder,
    rusqlite::{Connection, params},
    serde_json::{Value, json},
    std::{
        collections::{HashMap, HashSet},
        fs::{self, File},
        io::{BufRead, BufReader, BufWriter, Read, Write},
        path::{Path, PathBuf},
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, UNIX_EPOCH},
    },
};

/// The most that is unpacked, in bytes and files, and the longest line.
const MOST: u64 = 2 << 30;
const FILES: usize = 50_000;
const LINE: u64 = 2 << 20;

/// Where the lines that come now go.
enum Goes {
    File(BufWriter<File>, Duration),
    Rows,
    Nowhere,
}

/// Only a token issued for a file in the last completed copy may reuse it.
/// The peer never chooses a source path or sees local filenames.
#[derive(Default)]
pub(super) struct Inventory {
    previous: PathBuf,
    known: HashMap<String, PathBuf>,
}

impl Inventory {
    pub(super) fn load(previous: &Path) -> Self {
        let mut known: HashMap<String, PathBuf> = fs::read(previous.join("inventory.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        known.retain(|token, path| {
            valid(token)
                && path
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                && previous
                    .join(path)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file())
        });
        Self {
            previous: previous.into(),
            known,
        }
    }

    pub(super) fn tokens(&self) -> Vec<u8> {
        let mut tokens = Vec::new();
        for token in self.known.keys() {
            tokens.extend_from_slice(token.as_bytes());
            tokens.push(b'\n');
        }
        tokens
    }
}

fn valid(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Unpacks `told`, the compressed answer, into the empty folder `dir`, and
/// answers the home folder there.
pub(super) fn unpack(
    told: impl Read,
    dir: &Path,
    stopped: &AtomicBool,
    mut prior: Inventory,
) -> Result<String, String> {
    let failed = |error: std::io::Error| format!("what it sent could not be kept: {error}");
    let mut lines = BufReader::new(GzDecoder::new(told).take(MOST));
    let mut home = String::new();
    let (mut to, mut files, mut line) = (Goes::Nowhere, 0, Vec::new());
    let mut chats = Chats::new(dir);
    let mut inventory = HashMap::new();
    let mut version = None;
    let mut database = false;
    let mut reused = 0_u64;
    let mut stamp = None;
    loop {
        if stopped.load(Ordering::Relaxed) {
            return Err("it was stopped".to_owned());
        }
        line.clear();
        let read = (&mut lines).take(LINE).read_until(b'\n', &mut line);
        let read = read.map_err(|_| "its answer was cut short".to_owned())?;
        if read == 0 {
            // Without its `end` some of it is missing.
            return Err(if lines.get_ref().limit() == 0 {
                "it has too many chats to copy".to_owned()
            } else {
                "its answer was cut short".to_owned()
            });
        }
        if lines
            .get_ref()
            .limit()
            .saturating_add(lines.buffer().len() as u64)
            < reused
        {
            return Err("it has too many chats to copy".to_owned());
        }
        if line.pop() != Some(b'\n') {
            return Err("its answer was cut short".to_owned());
        }
        if let Some(row) = line.strip_prefix(b"\t") {
            match &mut to {
                Goes::File(file, _) => {
                    file.write_all(row).map_err(failed)?;
                    file.write_all(b"\n").map_err(failed)?;
                },
                Goes::Rows => chats.row(row)?,
                Goes::Nowhere => {},
            }
            continue;
        }
        close(std::mem::replace(&mut to, Goes::Nowhere)).map_err(failed)?;
        let line = String::from_utf8_lossy(&line);
        let (kind, rest) = line.split_once(' ').unwrap_or((&line, ""));
        if matches!(kind, "file" | "reuse") {
            files += 1;
            if files > FILES {
                return Err("it has too many chats to copy".to_owned());
            }
        }
        match kind {
            "end" => {
                chats.close()?;
                if let Some(stamp) = stamp {
                    fs::write(dir.join("stamp"), stamp).map_err(failed)?;
                    let file = File::create_new(dir.join("inventory.json")).map_err(failed)?;
                    let mut writer = BufWriter::new(file);
                    serde_json::to_writer(&mut writer, &inventory).map_err(|e| e.to_string())?;
                    writer.flush().map_err(failed)?;
                }
                return Ok(home);
            },
            "home" => home = rest.to_owned(),
            "stamp" if valid(rest) => stamp = Some(rest.to_owned()),
            "version" if valid(rest) => version = Some(rest.to_owned()),
            "reuse" => {
                let path = prior
                    .known
                    .remove(rest)
                    .ok_or("unknown transcript version")?;
                if path.starts_with(App::OpenCode.id()) {
                    if database {
                        return Err("duplicate database".into());
                    }
                    database = true;
                }
                let dest = dir.join(&path);
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent).map_err(failed)?;
                }
                let source = prior.previous.join(&path);
                reused = reused.saturating_add(source.metadata().map_err(failed)?.len());
                if reused > MOST {
                    return Err("it has too many chats to copy".to_owned());
                }
                if fs::hard_link(&source, &dest).is_err() {
                    let mut file = File::create_new(&dest).map_err(failed)?;
                    let mut old = File::open(source).map_err(failed)?;
                    std::io::copy(&mut old, &mut file).map_err(failed)?;
                    file.set_modified(old.metadata().and_then(|m| m.modified()).map_err(failed)?)
                        .map_err(failed)?;
                }
                inventory.insert(rest.to_owned(), path);
            },
            "rows" if rest == "opencode" => {
                if database {
                    return Err("duplicate database".into());
                }
                database = true;
                if let Some(token) = version.take() {
                    inventory.insert(token, PathBuf::from(App::OpenCode.id()).join("opencode.db"));
                }
                to = Goes::Rows;
            },
            "file" => {
                to = match place(rest) {
                    Some((path, at)) => {
                        let file = make(&dir.join(&path), at).map_err(failed)?;
                        if let Some(token) = version.take()
                            && matches!(file, Goes::File(..))
                        {
                            inventory.insert(token, path);
                        }
                        file
                    },
                    None => Goes::Nowhere,
                };
            },
            _ => {},
        }
    }
}

/// Where the file `said` (`<agent> <changed> <path>`) goes, and when it was
/// changed; nothing for a path none of ours names.
fn place(said: &str) -> Option<(PathBuf, Duration)> {
    let mut parts = said.splitn(3, ' ');
    let app = App::of(parts.next()?).filter(|app| *app != App::OpenCode)?;
    let time = parts.next()?;
    let at = match time.strip_suffix("ms") {
        Some(ms) => Duration::from_millis(ms.parse().ok()?),
        None => Duration::from_secs(time.parse().ok()?),
    };
    let path = parts.next()?;
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.len() <= 255
            && !part.contains(['\\', ':'])
            && !part.chars().any(char::is_control)
    };
    let names: Vec<&str> = path.split('/').collect();
    (names.len() <= 5 && names.iter().all(|name| plain(name))).then(|| {
        (
            names
                .iter()
                .fold(PathBuf::from(app.id()), |at, name| at.join(name)),
            at,
        )
    })
}

fn make(path: &Path, at: Duration) -> std::io::Result<Goes> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // One said twice is a trick, or two names this disk takes for one.
    Ok(match File::create_new(path) {
        Ok(file) => Goes::File(BufWriter::new(file), at),
        Err(_) => Goes::Nowhere,
    })
}

fn close(to: Goes) -> std::io::Result<()> {
    let Goes::File(file, at) = to else {
        return Ok(());
    };
    let file = file.into_inner().map_err(|error| error.into_error())?;
    // A list is by when a chat was last changed there.
    let changed = UNIX_EPOCH.checked_add(at);
    changed.map_or(Ok(()), |changed| file.set_modified(changed))
}

/// OpenCode's chats, in a database as OpenCode 2 has it.
struct Chats {
    path: PathBuf,
    database: Option<Connection>,
    /// Those told of.
    known: HashSet<String>,
    said: i64,
}

impl Chats {
    fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(App::OpenCode.id()).join("opencode.db"),
            database: None,
            known: HashSet::new(),
            said: 0,
        }
    }

    fn row(&mut self, row: &[u8]) -> Result<(), String> {
        // One that does not read is left out, as in any agent's files.
        let Ok(row) = serde_json::from_slice::<Value>(row) else {
            return Ok(());
        };
        self.add(&row)
            .map_err(|error| format!("what it sent could not be kept: {error}"))
    }

    fn add(&mut self, row: &Value) -> rusqlite::Result<()> {
        if self.database.is_none() {
            self.database = Some(open(&self.path)?);
        }
        let Some(database) = &self.database else {
            return Ok(());
        };
        if let Some(chat) = row["chat"].as_str() {
            if !self.known.insert(chat.to_owned()) {
                return Ok(());
            }
            let (cwd, title) = (
                row["cwd"].as_str().unwrap_or_default(),
                row["title"].as_str(),
            );
            database
                .prepare_cached("INSERT INTO session_v2 VALUES (?1, NULL, ?2, ?3, ?4, NULL)")?
                .execute(params![chat, cwd, title, row["at"].as_i64().unwrap_or(0)])?;
        } else if let (Some(chat), Some(text)) = (row["in"].as_str(), row["text"].as_str())
            && self.known.contains(chat)
        {
            let (kind, data) = if row["user"] == true {
                ("user", json!({ "text": text }))
            } else {
                let text = json!({ "type": "text", "text": text });
                ("assistant", json!({ "content": [text] }))
            };
            self.said += 1;
            database
                .prepare_cached("INSERT INTO session_message VALUES (?1, ?2, ?3, ?1, ?4)")?
                .execute(params![self.said, chat, kind, data.to_string()])?;
        }
        Ok(())
    }

    fn close(&mut self) -> Result<(), String> {
        let done = self.database.take().map(|database| {
            database.execute_batch(
                "CREATE INDEX said ON session_message (session_id, seq);
                 COMMIT;",
            )
        });
        done.unwrap_or(Ok(())).map_err(|error| error.to_string())
    }
}

fn open(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(folder) = path.parent() {
        // What goes wrong here goes wrong as it is opened too.
        let _ = fs::create_dir_all(folder);
    }
    let database = Connection::open(path)?;
    database.execute_batch(
        "PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         BEGIN;
         CREATE TABLE session_v2 (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT,
                                  title TEXT, time_updated INTEGER, time_archived INTEGER);
         CREATE TABLE session_message (id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                                       seq INTEGER, data TEXT);
         CREATE TABLE session_part (message_id TEXT, ordinal INTEGER, type TEXT, data TEXT);",
    )?;
    Ok(database)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        flate2::{Compression, write::GzEncoder},
    };

    fn told(text: &str) -> (tempfile::TempDir, Result<String, String>) {
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(text.as_bytes()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("in");
        fs::create_dir(&inside).unwrap();
        let found = unpack(
            &packed.finish().unwrap()[..],
            &inside,
            &AtomicBool::new(false),
            Inventory::default(),
        );
        (dir, found)
    }

    #[test]
    fn files_go_where_their_agent_keeps_them_and_nowhere_else() {
        let (dir, found) = told(
            "home /home/me\nfile claude 100 -work/a.jsonl\n\t{\"a\":1}\n\t\tfile x\nfile claude 1 \
             ../../out.jsonl\n\tno\nfile claude 1 /out.jsonl\n\tno\nfile nobody 1 a/b\n\tno\nfile \
             opencode 1 opencode.db\n\tno\nfile claude 1 a/..\\..\\b\n\tno\nfile claude 1 \
             -work/a.jsonl\n\tagain\nend\n",
        );
        assert_eq!(found.unwrap(), "/home/me");
        let kept = dir.path().join("in/claude/-work/a.jsonl");
        assert_eq!(fs::read_to_string(&kept).unwrap(), "{\"a\":1}\n\tfile x\n");
        let changed = fs::metadata(&kept).unwrap().modified().unwrap();
        assert_eq!(changed, UNIX_EPOCH + Duration::from_secs(100));
        let names = |dir: &Path| -> Vec<_> {
            let all = fs::read_dir(dir).unwrap();
            all.map(|one| one.unwrap().file_name()).collect()
        };
        assert_eq!(names(dir.path()), ["in"]);
        assert_eq!(names(&dir.path().join("in")), ["claude"]);
        assert_eq!(names(&dir.path().join("in/claude")), ["-work"]);
    }

    #[test]
    fn live_changes_keep_milliseconds_and_cannot_reuse_unknown_paths() {
        let (_, at) = place("claude 100123ms -work/a.jsonl").unwrap();
        assert_eq!(at, Duration::from_millis(100123));
        for token in ["../about.json", &"a".repeat(64)] {
            assert!(
                told(&format!("home /home/me\nreuse {token}\nend\n"))
                    .1
                    .is_err()
            );
        }
    }

    #[test]
    fn an_answer_cut_short_is_no_answer() {
        assert!(
            told("home /home/me\nfile claude 1 a/b.jsonl\n\t{}\n")
                .1
                .is_err()
        );
        assert!(told("home /home/me\nend").1.is_err());
        let long = format!("file claude 1 a/b.jsonl\n\t{}\nend\n", "x".repeat(3 << 20));
        assert!(told(&long).1.is_err());
    }
}
