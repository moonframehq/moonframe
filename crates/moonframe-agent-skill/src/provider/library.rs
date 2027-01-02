//! A private, on-demand catalogue for the composer. Directory traversal,
//! parsing and file changes all happen on the provider thread. Neither file
//! contents nor the list of installed skills are published to other mods.

use {
    super::Folders,
    moonframe_packages::packages::valid_name,
    moonframe_providers::{Components, Handle, from_json},
    serde_json::{Value, json},
    sha2::{Digest as _, Sha256},
    std::{
        fs::{self, File},
        io::{Read as _, Write as _},
        path::{Path, PathBuf},
    },
    yaml_rust2::YamlLoader,
};

const SKILLS: &[&str] = &[
    // keep-sorted start
    ".agents/skills",
    ".claude/skills",
    ".codex/skills",
    ".config/agents/skills",
    ".config/goose/skills",
    ".goose/skills",
    // keep-sorted end
];
const AGENTS: &[&str] = &[
    // keep-sorted start
    ".agents/agents",
    ".claude/agents",
    ".config/goose/agents",
    ".goose/agents",
    // keep-sorted end
];
const LOCAL: &str = "Simple";
const LIMIT: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 512;

fn plain(path: &Path, directory: bool) -> bool {
    path.symlink_metadata().is_ok_and(|m| {
        if directory {
            m.is_dir()
        } else {
            m.is_file()
        }
    })
}

fn read(path: &Path) -> Option<String> {
    if !plain(path, false) {
        return None;
    }
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= LIMIT as usize && !text.contains('\0')).then_some(text)
}

fn revision(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Skill names and descriptions can be quoted or span multiple lines.
fn entry(path: &Path, source: &str, key: &str, skill: bool, detail: bool) -> Option<Value> {
    let text = read(path)?;
    let normalized = text.replace("\r\n", "\n");
    let (header, body) = if let Some(rest) = normalized.strip_prefix("---\n") {
        let (header, body) = rest.split_once("\n---\n")?;
        (Some(header), body.trim())
    } else {
        (None, normalized.trim())
    };
    let yaml = header.and_then(|s| YamlLoader::load_from_str(s).ok());
    let field = |key: &str| yaml.as_ref()?.first()?[key].as_str().map(str::trim);
    let name = field("name").filter(|name| !name.is_empty()).unwrap_or(key);
    let summary = field("description").unwrap_or_else(|| body.lines().next().unwrap_or(""));
    let mut item = json!({
        "name": name.chars().take(120).collect::<String>(),
        "description": summary.chars().take(320).collect::<String>(),
        "source": source, "key": key, "skill": skill,
        "model": field("model").unwrap_or("").chars().take(200).collect::<String>(),
        "agent": field("agent").unwrap_or("").chars().take(64).collect::<String>(),
        "local_file": source == LOCAL,
    });
    if detail {
        item["body"] = json!(body);
        item["revision"] = json!(revision(&text));
    }
    Some(item)
}

struct Source {
    label: &'static str,
    root: PathBuf,
    skill: bool,
}

impl Source {
    fn file(&self, key: &str) -> Option<PathBuf> {
        if !plain(&self.root, true)
            || key.is_empty()
            || key.starts_with('.')
            || key.contains(['/', '\\', ':'])
            || key.chars().any(char::is_control)
        {
            return None;
        }
        if !self.skill {
            return Some(self.root.join(format!("{key}.md")));
        }
        let folder = self.root.join(key);
        plain(&folder, true).then(|| folder.join("SKILL.md"))
    }

    fn list(&self, items: &mut Vec<Value>) -> bool {
        if !plain(&self.root, true) {
            return false;
        }
        let Ok(dir) = fs::read_dir(&self.root) else {
            return false;
        };
        for entry_path in dir.flatten() {
            if items.len() == MAX_ENTRIES {
                return true;
            }
            let Ok(name) = entry_path.file_name().into_string() else {
                continue;
            };
            let Some(key) = (if self.skill {
                Some(name.as_str())
            } else {
                name.strip_suffix(".md")
            }) else {
                continue;
            };
            let Some(path) = self.file(key) else {
                continue;
            };
            if let Some(item) = entry(&path, self.label, key, self.skill, false) {
                items.push(item);
            }
        }
        false
    }
}

impl Folders {
    pub(super) fn library(&self, host: &Handle, from: &str, message: &Value) {
        if !Components::from_settings(host.settings(), "components").allows(from) {
            return;
        }
        let mut answer = self
            .request(message)
            .unwrap_or_else(|error| json!({"problem": self.told(&error)}));
        answer["ticket"] = message["ticket"].clone();
        if let Ok(data) = from_json(&answer) {
            host.send_to_origin(host.origin(), from, data);
        }
    }

    fn sources(&self) -> Vec<Source> {
        let mut sources = Vec::new();
        if let Some(user) = &self.user {
            sources.push(Source {
                label: LOCAL,
                root: user.join("specialists"),
                skill: false,
            });
        }
        if let Some(home) = &self.home {
            for (dirs, skill) in [(AGENTS, false), (SKILLS, true)] {
                for &label in dirs {
                    sources.push(Source {
                        label,
                        root: home.join(label),
                        skill,
                    });
                }
            }
        }
        sources
    }

    fn request(&self, msg: &Value) -> Result<Value, String> {
        let action = msg["library"].as_str().unwrap_or_default();
        let key = msg["key"].as_str().unwrap_or_default();
        let sources = self.sources();
        match action {
            "read" => {
                let source = sources
                    .iter()
                    .find(|s| s.label == msg["source"])
                    .ok_or("Unknown source")?;
                let path = source
                    .file(key)
                    .ok_or("This file is unavailable. Refresh the library.")?;
                return entry(&path, source.label, key, source.skill, true)
                    .map(|item| json!({ "item": item }))
                    .ok_or_else(|| "Could not read this file. Refresh the library.".into());
            },
            "save" | "delete" => {
                let source = sources
                    .iter()
                    .find(|s| s.label == LOCAL)
                    .ok_or("Missing Simple profile")?;
                let _lock = self.lock()?;
                update(source, msg, key, action == "delete")?;
            },
            "list" => {},
            _ => return Err("Unknown library request".into()),
        }
        let mut items = Vec::new();
        let truncated = sources.iter().any(|source| source.list(&mut items));
        items.sort_by_cached_key(|item| item["name"].as_str().unwrap_or_default().to_lowercase());
        Ok(json!({ "items": items, "truncated": truncated }))
    }
}

fn update(source: &Source, msg: &Value, key: &str, delete: bool) -> Result<(), String> {
    if !valid_name(key) || key.len() > 64 || msg["source"] != LOCAL {
        return Err(
            "Use a short ID with lowercase letters, numbers, dashes or underscores.".into(),
        );
    }
    if !source.root.try_exists().map_err(|e| e.to_string())? {
        fs::create_dir_all(&source.root).map_err(|e| e.to_string())?;
    }
    let path = source
        .file(key)
        .ok_or("Use a regular folder for specialists.")?;
    let expected = msg["revision"].as_str();
    if let Some(expected) = expected {
        if read(&path).is_none_or(|s| revision(&s) != expected) {
            return Err("This specialist changed. Refresh before editing it.".into());
        }
    } else if delete || path.symlink_metadata().is_ok() {
        return Err("This ID is already in use. Pick another.".into());
    }
    if delete {
        return fs::remove_file(path).map_err(|e| e.to_string());
    }
    let value = |key: &str| msg[key].as_str().unwrap_or_default().trim();
    let body = value("body");
    if body.is_empty() || value("name").is_empty() || body.contains('\0') {
        return Err("Give your specialist a name and instructions.".into());
    }
    let mut text = String::from("---\n");
    for (key, limit) in [
        ("name", 120),
        ("description", 320),
        ("agent", 64),
        ("model", 200),
    ] {
        let field = value(key);
        if field.chars().count() > limit || field.chars().any(char::is_control) {
            return Err(format!(
                "Use a single line of up to {limit} characters for {key}."
            ));
        }
        if !field.is_empty() {
            text.push_str(&format!("{key}: {}\n", json!(field)));
        }
    }
    text.push_str(&format!("---\n\n{body}\n"));
    if text.len() > LIMIT as usize {
        return Err("Shorten the instructions to fit in 64 KiB.".into());
    }
    let mut file = tempfile::NamedTempFile::new_in(&source.root).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    if expected.is_some() {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }
    .map(drop)
    .map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
