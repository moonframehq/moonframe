//! The only ambient filesystem operation is opening the directory named by the user.
use std::{
    io::{self, Read, Write},
    path::{Component, Path},
};

use cap_std::fs::{Dir, OpenOptions};
use serde_json::{Value, json};

const LIMIT: usize = 48 * 1024;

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
        let extra = match name {
            "read_file" | "list_files" => None,
            "search" => Some("query"),
            "write_file" if self.create => Some("content"),
            _ => return false,
        };
        let Some(path) = args["path"].as_str() else {
            return false;
        };
        !path.is_empty()
            && path.len() <= 4096
            && Path::new(path)
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
            && args
                .as_object()
                .is_some_and(|map| map.len() == 1 + usize::from(extra.is_some()))
            && extra.is_none_or(|key| {
                args[key]
                    .as_str()
                    .is_some_and(|s| s.len() <= LIMIT && (key != "query" || !s.is_empty()))
            })
    }

    pub fn run(&self, name: &str, args: &Value) -> io::Result<Value> {
        if !self.allows(name, args) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let path = args["path"].as_str().unwrap();
        if name == "list_files" {
            let mut names = self
                .root
                .read_dir(path)?
                .take(129)
                .map(|item| item.map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect::<io::Result<Vec<_>>>()?;
            let truncated = names.len() > 128;
            names.truncate(128);
            names.sort();
            return Ok(json!({"names":names,"truncated":truncated}));
        }
        if name == "write_file" {
            let content = args["content"].as_str().unwrap();
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut file = self.root.open_with(path, &options)?;
            file.write_all(content.as_bytes())?;
            file.sync_all()?;
            return Ok(json!({"created":path,"bytes":content.len()}));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::custom_flags(
            &mut options,
            rustix::fs::OFlags::NONBLOCK.bits() as i32,
        );
        let file = self.root.open_with(path, &options)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::other("expected a regular file"));
        }
        let mut text = String::new();
        file.take(LIMIT as u64 + 1).read_to_string(&mut text)?;
        if text.len() > LIMIT {
            return Err(io::Error::other("file exceeds 48 KiB"));
        }
        if name == "read_file" {
            return Ok(Value::String(text));
        }
        let query = args["query"].as_str().unwrap();
        let mut matches = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(query));
        let lines: Vec<_> = matches
            .by_ref()
            .take(128)
            .map(|(i, line)| json!({"line":i+1,"text":line}))
            .collect();
        Ok(json!({"matches":lines,"truncated":matches.next().is_some()}))
    }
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
}
