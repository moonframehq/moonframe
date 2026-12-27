//! What another computer told (`tell.sh`), kept here as its agents keep their
//! chats there. That computer is not trusted: it says which files there are,
//! never where they go, and how much it may bring is bounded.

use {
    crate::apps::App,
    flate2::read::GzDecoder,
    rusqlite::{Connection, params},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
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

/// What it said of itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Told {
    pub(super) home: String,
    /// The agents whose chats could not be read there.
    pub(super) unread: Vec<App>,
}

/// Where the lines that come now go.
enum Goes {
    File(BufWriter<File>, u64),
    Rows(u8),
    Nowhere,
}

/// Unpacks `told`, the compressed answer, into the empty folder `dir`.
pub(super) fn unpack(told: impl Read, dir: &Path, stopped: &AtomicBool) -> Result<Told, String> {
    let failed = |error: std::io::Error| format!("what it sent could not be kept: {error}");
    let mut lines = BufReader::new(GzDecoder::new(told).take(MOST));
    let mut about = Told::default();
    let (mut to, mut files, mut line) = (Goes::Nowhere, 0, Vec::new());
    let mut chats = Chats::new(dir);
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
        if line.pop() != Some(b'\n') {
            return Err("its answer was cut short".to_owned());
        }
        if let Some(row) = line.strip_prefix(b"\t") {
            match &mut to {
                Goes::File(file, _) => {
                    file.write_all(row).map_err(failed)?;
                    file.write_all(b"\n").map_err(failed)?;
                },
                Goes::Rows(version) => chats.row(*version, row)?,
                Goes::Nowhere => {},
            }
            continue;
        }
        close(std::mem::replace(&mut to, Goes::Nowhere)).map_err(failed)?;
        let line = String::from_utf8_lossy(&line);
        let (kind, rest) = line.split_once(' ').unwrap_or((&line, ""));
        match kind {
            "end" => {
                chats.close()?;
                return Ok(about);
            },
            "home" => about.home = rest.to_owned(),
            "unread" => about.unread.extend(App::of(rest)),
            "rows" => {
                let version = rest
                    .strip_prefix("opencode ")
                    .and_then(|said| said.parse().ok());
                to = version.map_or(Goes::Nowhere, Goes::Rows);
            },
            "file" => {
                files += 1;
                if files > FILES {
                    return Err("it has too many chats to copy".to_owned());
                }
                to = match place(rest) {
                    Some((path, at)) => make(&dir.join(path), at).map_err(failed)?,
                    None => Goes::Nowhere,
                };
            },
            _ => {},
        }
    }
}

/// Where the file `said` (`<agent> <changed> <path>`) goes, and when it was
/// changed; nothing for a path none of ours names.
fn place(said: &str) -> Option<(PathBuf, u64)> {
    let mut parts = said.splitn(3, ' ');
    let app = App::of(parts.next()?).filter(|app| *app != App::OpenCode)?;
    let at = parts.next()?.parse().ok()?;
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

fn make(path: &Path, at: u64) -> std::io::Result<Goes> {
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
    let changed = UNIX_EPOCH.checked_add(Duration::from_secs(at));
    changed.map_or(Ok(()), |changed| file.set_modified(changed))
}

/// OpenCode's chats, in a database as OpenCode 2 has it.
struct Chats {
    path: PathBuf,
    database: Option<Connection>,
    /// The version each chat was told of by, the newer first.
    known: HashMap<String, u8>,
    said: i64,
}

impl Chats {
    fn new(dir: &Path) -> Self {
        Self {
            path: dir.join(App::OpenCode.id()).join("opencode.db"),
            database: None,
            known: HashMap::new(),
            said: 0,
        }
    }

    fn row(&mut self, version: u8, row: &[u8]) -> Result<(), String> {
        // One that does not read is left out, as in any agent's files.
        let Ok(row) = serde_json::from_slice::<Value>(row) else {
            return Ok(());
        };
        self.add(version, &row)
            .map_err(|error| format!("what it sent could not be kept: {error}"))
    }

    fn add(&mut self, version: u8, row: &Value) -> rusqlite::Result<()> {
        if self.database.is_none() {
            self.database = Some(open(&self.path)?);
        }
        let Some(database) = &self.database else {
            return Ok(());
        };
        if let Some(chat) = row["chat"].as_str() {
            if self.known.contains_key(chat) {
                return Ok(());
            }
            self.known.insert(chat.to_owned(), version);
            let (cwd, title) = (
                row["cwd"].as_str().unwrap_or_default(),
                row["title"].as_str(),
            );
            // Zero or one, as SQLite says it.
            let hidden = (row["hidden"] != 0).then_some(1);
            database
                .prepare_cached("INSERT INTO session_v2 VALUES (?1, NULL, ?2, ?3, ?4, ?5)")?
                .execute(params![
                    chat,
                    cwd,
                    title,
                    row["at"].as_i64().unwrap_or(0),
                    hidden
                ])?;
        } else if let (Some(chat), Some(text)) = (row["in"].as_str(), row["text"].as_str())
            && self.known.get(chat) == Some(&version)
        {
            let (kind, data) = if row["user"] == 1 {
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

    fn told(text: &str) -> (tempfile::TempDir, Result<Told, String>) {
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(text.as_bytes()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("in");
        fs::create_dir(&inside).unwrap();
        let found = unpack(
            &packed.finish().unwrap()[..],
            &inside,
            &AtomicBool::new(false),
        );
        (dir, found)
    }

    #[test]
    fn files_go_where_their_agent_keeps_them_and_nowhere_else() {
        let (dir, found) = told(
            "home /home/me\nfile claude 100 -work/a.jsonl\n\t{\"a\":1}\n\t\tfile x\nfile claude 1 \
             ../../out.jsonl\n\tno\nfile claude 1 /out.jsonl\n\tno\nfile nobody 1 a/b\n\tno\nfile \
             opencode 1 opencode.db\n\tno\nfile claude 1 a/..\\..\\b\n\tno\nfile claude 1 \
             -work/a.jsonl\n\tagain\nunread opencode\nend\n",
        );
        assert_eq!(found.unwrap(), Told {
            home: "/home/me".to_owned(),
            unread: vec![App::OpenCode],
        });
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
