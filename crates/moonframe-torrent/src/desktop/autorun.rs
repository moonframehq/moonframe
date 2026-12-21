//! Run a program when a torrent is added or completes, as qBittorrent's
//! `autorun_*` preferences say. qBittorrent runs it itself; for the native
//! engine the provider does, without a shell: the command line is split
//! into words once, quotes kept as a shell would, and each parameter
//! (`%N %L %G %F %R %D %C %Z %T %I %J %K`) is put inside the word it is in,
//! so a torrent's name is never read as a command or as more arguments.

use {
    serde_json::{Map, Value},
    std::process::{Command, Stdio},
};

/// Split `line` into words: blanks between them, `'...'` taken as is,
/// `"..."` with `\"` and `\\`, a backslash elsewhere keeping the next
/// character.
pub(crate) fn split(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            },
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("A quote is not closed".to_owned()),
                    }
                }
            },
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            },
                            None => return Err("A quote is not closed".to_owned()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("A quote is not closed".to_owned()),
                    }
                }
            },
            '\\' => {
                started = true;
                if let Some(c) = chars.next() {
                    word.push(c);
                }
            },
            c => {
                started = true;
                word.push(c);
            },
        }
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// What each parameter stands for, for one torrent.
pub(crate) struct Params {
    pub name: String,
    pub category: String,
    pub tags: String,
    pub content: String,
    pub root: String,
    pub save_path: String,
    pub files: usize,
    pub size: i64,
    pub tracker: String,
    pub v1: String,
    pub v2: String,
    pub id: String,
}

impl Params {
    /// From the torrent's fields (`sync/maindata`'s names) and how many
    /// files it has.
    pub(crate) fn of(hash: &str, fields: &Map<String, Value>, files: usize) -> Self {
        let text = |key: &str| {
            fields
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let save_path = text("save_path");
        let content = match text("content_path") {
            path if !path.is_empty() => path,
            _ => format!("{}/{}", save_path.trim_end_matches('/'), text("name")),
        };
        let v1 = match text("infohash_v1") {
            v1 if !v1.is_empty() => v1,
            _ if hash.len() == 40 => hash.to_owned(),
            _ => String::new(),
        };
        Self {
            name: text("name"),
            category: text("category"),
            tags: text("tags"),
            root: if files > 1 {
                content.clone()
            } else {
                String::new()
            },
            content,
            save_path,
            files,
            size: fields.get("size").and_then(Value::as_i64).unwrap_or(0),
            tracker: text("tracker"),
            v1,
            v2: text("infohash_v2"),
            id: hash.to_owned(),
        }
    }

    fn value(&self, key: char) -> Option<String> {
        Some(match key {
            'N' => self.name.clone(),
            'L' => self.category.clone(),
            'G' => self.tags.clone(),
            'F' => self.content.clone(),
            'R' => self.root.clone(),
            'D' => self.save_path.clone(),
            'C' => self.files.to_string(),
            'Z' => self.size.to_string(),
            'T' => self.tracker.clone(),
            'I' => self.v1.clone(),
            'J' => self.v2.clone(),
            'K' => self.id.clone(),
            _ => return None,
        })
    }

    /// `word` with each parameter replaced, in one pass: what a value
    /// holds (a name with `%L` in it) is never replaced again.
    fn fill(&self, word: &str) -> String {
        let mut out = String::with_capacity(word.len());
        let mut chars = word.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%'
                && let Some(value) = chars.peek().and_then(|k| self.value(*k))
            {
                chars.next();
                out.push_str(&value);
            } else {
                out.push(c);
            }
        }
        out
    }
}

/// The program and its arguments `line` runs for `params`.
pub(crate) fn command(line: &str, params: &Params) -> Result<(String, Vec<String>), String> {
    let mut words = split(line)?.into_iter();
    let program = words.next().ok_or_else(|| "No program to run".to_owned())?;
    Ok((program, words.map(|w| params.fill(&w)).collect()))
}

/// Start it, its output dropped, and reap it once it ends.
pub(crate) fn run(program: &str, arguments: &[String]) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    std::thread::Builder::new()
        .name("riptide-autorun".to_owned())
        .spawn(move || {
            let _ = child.wait();
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{Params, command, split},
        serde_json::json,
    };

    #[test]
    fn a_line_splits_as_a_shell_would_without_running_one() {
        assert_eq!(split(r#"/bin/my\ tool "a \"b\"" 'c d' e\$f"#).unwrap(), [
            "/bin/my tool",
            "a \"b\"",
            "c d",
            "e$f"
        ]);
        assert_eq!(split("  ").unwrap(), Vec::<String>::new());
        assert_eq!(split("''").unwrap(), [""]);
        assert!(split("'open").is_err());
    }

    #[test]
    fn each_parameter_stays_one_argument_and_is_never_read_again() {
        let fields = json!({
            "name": "a; rm -rf ~ %L $(x)",
            "category": "tv",
            "tags": "hd, new",
            "save_path": "/data/",
            "size": 42,
            "tracker": "https://t.example/announce",
        });
        let params = Params::of(&"ab".repeat(20), fields.as_object().unwrap(), 3);
        let (program, args) = command(
            "/usr/bin/env \"%N\" %L-%Z %F %R %C %I %J %K %Q 100%",
            &params,
        )
        .unwrap();
        assert_eq!(program, "/usr/bin/env");
        assert_eq!(args, [
            "a; rm -rf ~ %L $(x)",
            "tv-42",
            "/data/a; rm -rf ~ %L $(x)",
            "/data/a; rm -rf ~ %L $(x)",
            "3",
            &"ab".repeat(20),
            "",
            &"ab".repeat(20),
            "%Q",
            "100%",
        ]);
        let single = Params::of("x", fields.as_object().unwrap(), 1);
        assert_eq!(single.root, "");
        assert_eq!(single.v1, "");
    }
}
