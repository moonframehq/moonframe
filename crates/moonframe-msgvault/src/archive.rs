//! What is asked of the archive, through the `msgvault` command.

use {
    serde::{Deserialize, Deserializer, de::DeserializeOwned},
    std::{
        io::Read as _,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        sync::atomic::{AtomicBool, Ordering},
        thread,
        time::{Duration, Instant},
    },
};

/// The most messages read of one year: a search with more is too wide to
/// read as a list.
pub(crate) const MOST: usize = 200;
/// How long one answer may take. The first starts msgvault's own server.
const WAIT: Duration = Duration::from_secs(60);
/// How long its server may take to get ready.
const COLD: Duration = Duration::from_secs(3);
/// How often a running command is looked at.
const LOOK: Duration = Duration::from_millis(5);
/// The largest answer, which is a file from a message.
const LARGEST: u64 = 256 << 20;

/// A message a search found.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Found {
    pub id: i64,
    #[serde(deserialize_with = "or_default")]
    pub subject: String,
    #[serde(deserialize_with = "or_default")]
    pub from_name: String,
    #[serde(deserialize_with = "or_default")]
    pub from_email: String,
    #[serde(deserialize_with = "or_default")]
    pub sent_at: String,
    #[serde(deserialize_with = "or_default")]
    pub snippet: String,
    #[serde(deserialize_with = "or_default")]
    pub match_snippet: String,
    #[serde(deserialize_with = "or_default")]
    pub size_estimate: u64,
    #[serde(deserialize_with = "or_default")]
    pub has_attachments: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Person {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub email: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct File {
    #[serde(deserialize_with = "or_default")]
    pub content_hash: String,
    #[serde(deserialize_with = "or_default")]
    pub filename: String,
    #[serde(deserialize_with = "or_default")]
    pub size: u64,
}

/// A whole message.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Message {
    pub id: i64,
    #[serde(deserialize_with = "or_default")]
    pub subject: String,
    #[serde(deserialize_with = "or_default")]
    pub from: Vec<Person>,
    #[serde(deserialize_with = "or_default")]
    pub to: Vec<Person>,
    #[serde(deserialize_with = "or_default")]
    pub cc: Vec<Person>,
    #[serde(deserialize_with = "or_default")]
    pub sent_at: String,
    #[serde(deserialize_with = "or_default")]
    pub body_text: String,
    #[serde(deserialize_with = "or_default")]
    pub body_html: String,
    #[serde(deserialize_with = "or_default")]
    pub attachments: Vec<File>,
}

/// `null` is what is not there.
fn or_default<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

pub(crate) trait Archive: Send + Sync {
    /// The year of its oldest message, if it can tell.
    fn first_year(&self) -> Option<i32>;
    /// The newest [`MOST`] that match, until `stop` is set.
    fn search(&self, query: &str, stop: &AtomicBool) -> Result<Vec<Found>, String>;
    fn message(&self, id: i64) -> Result<Message, String>;
    fn attachment(&self, hash: &str) -> Result<Vec<u8>, String>;
    /// The folders it is in on this computer.
    fn folders(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// msgvault's own folder (`MSGVAULT_HOME`, else `~/.msgvault`), and the one
/// its `config.toml` there may name for the mail, which msgvault reads from
/// the folder it is run in, as this app is, where it is a relative path.
fn folders_in(home: PathBuf, user: Option<&Path>) -> Vec<PathBuf> {
    let config = std::fs::read_to_string(home.join("config.toml")).unwrap_or_default();
    let config = config.parse::<toml::Table>().unwrap_or_default();
    let named = (config.get("data"))
        .and_then(|data| data.get("data_dir")?.as_str())
        .filter(|named| !named.trim().is_empty());
    let Some(named) = named else {
        return vec![home];
    };
    let data = expanded(Path::new(named), user);
    // One in the other counts once, unless a link leads out of it: those are
    // not followed.
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let (real_home, real_data) = (real(&home), real(&data));
    if real_data.starts_with(&real_home) {
        return vec![home];
    }
    if real_home.starts_with(&real_data) {
        return vec![data];
    }
    vec![home, data]
}

/// `path` with a leading `~` as the user's folder.
fn expanded(path: &Path, user: Option<&Path>) -> PathBuf {
    match (path.strip_prefix("~"), user) {
        (Ok(rest), Some(user)) => user.join(rest),
        _ => path.to_owned(),
    }
}

/// The `msgvault` the user installed.
pub(crate) struct Installed(PathBuf);

impl Installed {
    pub fn find() -> Option<Self> {
        let path = moonframe_providers::program::default_search_path();
        moonframe_providers::program::find("msgvault", &path).map(Self)
    }

    fn run(&self, args: &[&str], stop: &AtomicBool) -> Result<Vec<u8>, String> {
        let mut command = Command::new(&self.0);
        command
            .arg("--log-level=error")
            .args(args)
            .env("PATH", moonframe_providers::program::default_search_path());
        output(&mut command, WAIT, stop)
    }

    fn json<T: DeserializeOwned>(&self, args: &[&str], stop: &AtomicBool) -> Result<T, String> {
        serde_json::from_slice(&self.run(args, stop)?)
            .map_err(|error| format!("msgvault's answer can't be read: {error}"))
    }
}

#[derive(Deserialize)]
struct Table {
    rows: Vec<Vec<Option<i64>>>,
}

impl Archive for Installed {
    fn first_year(&self) -> Option<i32> {
        // What has no date of its own is from 1970 or before mail was.
        let sql = "SELECT CAST(MIN(year) AS INT) FROM messages WHERE year > 1980";
        let until = Instant::now() + COLD;
        // Its server, just started, refuses this until its index is read.
        let table: Table = loop {
            match self.json(&["query", sql], &AtomicBool::new(false)) {
                Ok(table) => break table,
                Err(error) if error.contains("initializing") && Instant::now() < until => {
                    thread::sleep(COLD / 30);
                },
                Err(_) => return None,
            }
        };
        i32::try_from((*table.rows.first()?.first()?)?).ok()
    }

    fn search(&self, query: &str, stop: &AtomicBool) -> Result<Vec<Found>, String> {
        let most = MOST.to_string();
        // After `--`, a query is never an option.
        let args = ["search", "--json", "--snippet", "-n", &most, "--", query];
        self.json::<Option<Vec<Found>>>(&args, stop)
            .map(Option::unwrap_or_default)
    }

    fn message(&self, id: i64) -> Result<Message, String> {
        let id = id.to_string();
        self.json(
            &["show-message", "--json", "--", &id],
            &AtomicBool::new(false),
        )
    }

    fn attachment(&self, hash: &str) -> Result<Vec<u8>, String> {
        if hash.is_empty() || !hash.chars().all(|char| char.is_ascii_hexdigit()) {
            return Err("this file is not kept in the archive".to_owned());
        }
        let args = ["export-attachment", hash, "--output", "-"];
        self.run(&args, &AtomicBool::new(false))
    }

    fn folders(&self) -> Vec<PathBuf> {
        let user = std::env::home_dir();
        let home = std::env::var_os("MSGVAULT_HOME")
            .filter(|home| !home.is_empty())
            .map(|home| expanded(Path::new(&home), user.as_deref()))
            .or_else(|| Some(user.as_ref()?.join(".msgvault")));
        home.map(|home| folders_in(home, user.as_deref()))
            .unwrap_or_default()
    }
}

/// What `command` prints, unless it fails, takes longer than `wait` or
/// `stop` is set.
fn output(command: &mut Command, wait: Duration, stop: &AtomicBool) -> Result<Vec<u8>, String> {
    let failed = |error: std::io::Error| format!("msgvault can't be run: {error}");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        thread::Builder::new()
            .name("msgvault-read".to_owned())
            .spawn(move || {
                let mut told = Vec::new();
                if let Some(pipe) = pipe {
                    let _ = pipe.take(LARGEST).read_to_end(&mut told);
                }
                told
            })
    };
    let out = read(out.map(|pipe| Box::new(pipe) as _)).map_err(failed)?;
    let err = read(err.map(|pipe| Box::new(pipe) as _)).map_err(failed)?;
    let status = wait_for(&mut child, wait, stop);
    // Killed, it may leave its server holding the pipes: they aren't waited for.
    let status = status?;
    let told = out.join().unwrap_or_default();
    if status.success() {
        return Ok(told);
    }
    let said = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    Err(problem(&said))
}

fn wait_for(
    child: &mut Child,
    wait: Duration,
    stop: &AtomicBool,
) -> Result<std::process::ExitStatus, String> {
    let until = Instant::now() + wait;
    let why = loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if stop.load(Ordering::SeqCst) => break "stopped",
            Ok(None) if Instant::now() > until => break "msgvault took too long to answer",
            Ok(None) => thread::sleep(LOOK),
            Err(_) => break "msgvault was lost",
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(why.to_owned())
}

/// What went wrong, of what it printed.
fn problem(said: &str) -> String {
    let line = said
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("Error: "))
        .or_else(|| said.lines().rev().find(|line| !line.trim().is_empty()));
    line.map_or("msgvault failed".to_owned(), |line| {
        line.trim().chars().take(300).collect()
    })
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sh(script: &str, wait: Duration, stop: bool) -> Result<Vec<u8>, String> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        output(&mut command, wait, &AtomicBool::new(stop))
    }

    #[test]
    fn a_command_answers_fails_or_is_ended() {
        assert_eq!(sh("printf hi; echo no >&2", WAIT, false).unwrap(), b"hi");
        let failed = sh(
            "echo 'Error: bad query' >&2; echo log >&2; exit 1",
            WAIT,
            false,
        );
        assert_eq!(failed.unwrap_err(), "bad query");
        let slow = sh("sleep 30", Duration::from_millis(50), false);
        assert!(slow.unwrap_err().contains("too long"));
        assert_eq!(sh("sleep 30", WAIT, true).unwrap_err(), "stopped");
    }

    #[test]
    fn what_is_null_is_not_there() {
        let read: Found =
            serde_json::from_str(r#"{ "id": 4, "subject": null, "more": [] }"#).unwrap();
        assert_eq!((read.id, read.subject.as_str()), (4, ""));
    }

    #[test]
    fn the_archive_is_where_its_config_says() {
        let dir = tempfile::tempdir().unwrap();
        let (home, user) = (dir.path().join("vault"), Path::new("/home/alex"));
        let folders = || folders_in(home.clone(), Some(user));
        assert_eq!(folders(), std::slice::from_ref(&home));
        std::fs::create_dir(&home).unwrap();
        let says = |text: &str| std::fs::write(home.join("config.toml"), text).unwrap();
        says("[data]\ndata_dir = \"~/mail\"");
        assert_eq!(folders(), [home.clone(), user.join("mail")]);
        says("[data]\ndata_dir = \"~\"");
        assert_eq!(folders(), [home.clone(), user.to_owned()]);
        says("[data]\ndata_dir = \"mail\"");
        assert_eq!(folders(), [home.clone(), PathBuf::from("mail")]);

        // One inside is counted with it, but not where a link leads out.
        let data = home.join("data");
        let inside = format!("[data]\ndata_dir = {data:?}");
        says(&inside);
        std::fs::create_dir(&data).unwrap();
        assert_eq!(folders(), std::slice::from_ref(&home));
        std::fs::remove_dir(&data).unwrap();
        let disk = dir.path().join("disk");
        std::fs::create_dir(&disk).unwrap();
        std::os::unix::fs::symlink(&disk, &data).unwrap();
        assert_eq!(folders(), [home.clone(), data.clone()]);
        says("not a table");
        assert_eq!(folders(), std::slice::from_ref(&home));
    }
}
