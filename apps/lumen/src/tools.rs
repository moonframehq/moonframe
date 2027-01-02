//! The only ambient filesystem operation is opening the directory named by the user.
use std::{
    io::{self, Read, Write},
    path::{Component, Path},
};

use {
    cap_std::fs::{Dir, OpenOptions},
    serde_json::{Value, json},
};

const LIMIT: usize = 48 * 1024;

// JSON escapes a single control byte as up to six bytes. Leave space for
// the envelope and the line numbers of all 128 search hits.
pub(super) const RESULT_LIMIT: usize = 6 * LIMIT + 8192;

const EXISTS: &str = "File already exists";
const MISSING: &str = "Path not found";
const DENIED: &str = "Permission denied";
const INVALID: &str = "Expected UTF-8 text";
const LARGE: &str = "File exceeds 48 KiB";
const NOT_FILE: &str = "Expected a regular file";

pub(super) fn failure_message(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists => EXISTS.into(),
        io::ErrorKind::NotFound => MISSING.into(),
        io::ErrorKind::PermissionDenied => DENIED.into(),
        io::ErrorKind::InvalidData => INVALID.into(),
        _ => error.to_string(),
    }
}

// Never show raw provider, filesystem or harness diagnostics in the TUI.
pub(super) fn failure_hint(error: &Value) -> &'static str {
    match error.as_str() {
        Some("Tool is unavailable or disabled") => "Tool disabled",
        Some("outside workspace permissions") => DENIED,
        Some(message) => [EXISTS, MISSING, DENIED, INVALID, LARGE, NOT_FILE]
            .into_iter()
            .find(|&hint| hint == message)
            .unwrap_or("Tool failed"),
        None => "Tool failed",
    }
}

enum Operation<'a> {
    // keep-sorted start
    Create(&'a str),
    List,
    Read,
    Search(&'a str),
    // keep-sorted end
}

pub(super) struct Workspace {
    root: Dir,
    create: bool,
}

impl Workspace {
    pub fn open(path: &Path, create: bool) -> io::Result<Self> {
        let root = Dir::open_ambient_dir(path, cap_std::ambient_authority())?;
        Ok(Self { root, create })
    }

    pub fn schemas(&self) -> Vec<Value> {
        let schema = |name: &str, description: &str, keys: &[&str]| {
            let properties: serde_json::Map<_, _> = keys
                .iter()
                .map(|key| (key.to_string(), json!({"type":"string"})))
                .collect();
            json!({"type":"function","function":{"name":name,"description":description,
                "parameters":{"type":"object","properties":properties,"required":keys,"additionalProperties":false}}})
        };
        let mut tools = vec![
            schema(
                "list_files",
                "List up to 128 entries in a workspace directory. Use . for the root.",
                &["path"],
            ),
            schema(
                "read_file",
                "Read a workspace-relative UTF-8 file up to 48 KiB.",
                &["path"],
            ),
            schema(
                "search",
                "Find literal text in one workspace-relative UTF-8 file up to 48 KiB. Returns numbered lines.",
                &["path", "query"],
            ),
        ];
        if self.create {
            tools.push(schema(
                "write_file",
                "Create a new UTF-8 file up to 48 KiB. Cannot overwrite.",
                &["path", "content"],
            ));
        }
        tools
    }

    pub fn allows(&self, name: &str, args: &Value) -> bool {
        self.operation(name, args).is_some()
    }

    fn operation<'a>(&self, name: &str, args: &'a Value) -> Option<(&'a str, Operation<'a>)> {
        let fields = args.as_object()?;
        let path = fields.get("path")?.as_str()?;
        if path.is_empty()
            || path.len() > 4096
            || !Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        {
            return None;
        }
        let extra = |key: &str| fields.get(key)?.as_str().filter(|s| s.len() <= LIMIT);
        let operation = match (name, fields.len()) {
            ("read_file", 1) => Operation::Read,
            ("list_files", 1) => Operation::List,
            ("search", 2) => Operation::Search(extra("query").filter(|q| !q.is_empty())?),
            ("write_file", 2) if self.create => Operation::Create(extra("content")?),
            _ => return None,
        };
        Some((path, operation))
    }

    pub fn run(&self, name: &str, args: &Value) -> io::Result<Value> {
        let (path, operation) = self
            .operation(name, args)
            .ok_or(io::ErrorKind::PermissionDenied)?;
        match operation {
            Operation::List => self.list(path),
            Operation::Create(content) => {
                self.publish(Path::new(path), |file| {
                    file.write_all(content.as_bytes())?;
                    file.sync_all()
                })?;
                Ok(json!({"created":path,"bytes":content.len()}))
            },
            Operation::Read => self.read(path).map(Value::String),
            Operation::Search(query) => Ok(search(&self.read(path)?, query)),
        }
    }

    fn list(&self, path: &str) -> io::Result<Value> {
        let mut names = self
            .root
            .read_dir(path)?
            .take(129)
            .map(|item| item.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        let truncated = names.len() > 128;
        names.truncate(128);
        names.sort();
        Ok(json!({"names":names,"truncated":truncated}))
    }

    fn publish(
        &self,
        path: &Path,
        write: impl FnOnce(&mut cap_std::fs::File) -> io::Result<()>,
    ) -> io::Result<()> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        if !path
            .as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes())
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // Pin the parent directory for staging, publication and cleanup.
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let dir = self.root.open_dir(parent)?;
        let id = getrandom::u64().map_err(|_| io::Error::other("missing randomness"))?;
        let tmp = format!(".lumen-{id:016x}.tmp");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = dir.open_with(&tmp, &options)?;
        let written = write(&mut file);
        drop(file);
        // hard_link is atomic and never replaces an existing destination.
        let published = written.and_then(|()| dir.hard_link(&tmp, &dir, name));
        let cleanup = dir.remove_file(&tmp);
        published.and(cleanup)
    }

    fn read(&self, path: &str) -> io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::custom_flags(
            &mut options,
            rustix::fs::OFlags::NONBLOCK.bits() as i32,
        );
        let file = self.root.open_with(path, &options)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other(NOT_FILE));
        }
        let mut text = String::new();
        file.take(LIMIT as u64 + 1).read_to_string(&mut text)?;
        if text.len() > LIMIT {
            return Err(io::Error::other(LARGE));
        }
        Ok(text)
    }
}

fn search(text: &str, query: &str) -> Value {
    let mut matches = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(query));
    let lines: Vec<_> = matches
        .by_ref()
        .take(128)
        .map(|(i, line)| json!({"line":i+1,"text":line}))
        .collect();
    json!({"matches":lines,"truncated":matches.next().is_some()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_are_explicit_and_cannot_replace_or_escape() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("project");
        std::fs::create_dir(&dir).unwrap();
        let read = Workspace::open(&dir, false).unwrap();
        let create = Workspace::open(&dir, true).unwrap();
        let args = json!({"path":"notes","content":"first\nsecond"});
        assert!(read.run("write_file", &args).is_err());
        create.run("write_file", &args).unwrap();
        assert!(create.run("write_file", &args).is_err());
        assert_eq!(
            read.run("read_file", &json!({"path":"notes"})).unwrap(),
            "first\nsecond"
        );
        assert_eq!(
            read.run("list_files", &json!({"path":"."})).unwrap()["names"],
            json!(["notes"])
        );
        assert_eq!(
            read.run("search", &json!({"path":"notes","query":"second"}))
                .unwrap()["matches"][0]["line"],
            2
        );
        assert!(!create.allows("run_command", &json!({"path":"notes"})));
        for path in ["../escape", "/etc/passwd", "sub/../../escape"] {
            assert!(!create.allows("read_file", &json!({"path":path})));
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("..", dir.join("out")).unwrap();
            assert!(
                create
                    .run("write_file", &json!({"path":"out/escape","content":"oops"}))
                    .is_err()
            );
            assert!(!tmp.path().join("escape").exists());
        }
    }

    #[test]
    fn concurrent_creates_publish_only_one_complete_file() {
        let tmp = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(tmp.path(), true).unwrap();

        let create = |content: &str| {
            workspace.publish(Path::new("out"), |file| {
                file.write_all(content.as_bytes())?;
                Ok(())
            })
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| create("first"));
            let second = create("second");
            let first = first.join().unwrap();
            assert_ne!(first.is_ok(), second.is_ok());
            let expected = if first.is_ok() {
                "first"
            } else {
                "second"
            };
            assert_eq!(
                std::fs::read_to_string(tmp.path().join("out")).unwrap(),
                expected
            );
        });
        assert_eq!(tmp.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn failure_leaves_no_partial_and_allows_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(tmp.path(), true).unwrap();
        for written in [0, 4, 8] {
            let result = workspace.publish(Path::new("out"), |file| {
                file.write_all(&b"contents"[..written])?;
                Err(io::ErrorKind::StorageFull.into())
            });
            assert!(result.is_err());
            assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
        }
        workspace
            .run("write_file", &json!({"path":"out","content":"retry"}))
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("out")).unwrap(),
            "retry"
        );
    }

    #[test]
    fn escaping_does_not_exhaust_the_result_budget() {
        let text = "\0".repeat(LIMIT);
        for result in [search(&text, "\0"), Value::String(text)] {
            assert!(json!({"result":result}).to_string().len() <= RESULT_LIMIT);
        }
    }
}
