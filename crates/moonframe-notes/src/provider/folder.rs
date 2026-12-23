//! Where the vault is: `[settings] vault`, else the one last chosen, else
//! `~/Commonplace`.
//!
//! The choice is one file for every app that shows the vault, so another
//! app opens the same notes. A chosen folder that is not there (a drive not
//! mounted, a cloud folder not synced yet) is waited for, never replaced by
//! another vault.

use {
    super::{Provider, actions},
    moonframe_providers::{Handle, to_json},
    serde_json::{Value, json},
    std::{
        env, fs, io,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// How often to look whether a missing vault came back.
const RETRY: Duration = Duration::from_secs(2);

/// The vault to open when the provider starts.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Opened, and made first when it is not there.
    Folder(PathBuf),
    /// The one the person chose, not there now.
    Missing(PathBuf),
}

/// A chosen vault that is not there, and when it was last looked for.
pub(crate) struct Missing {
    path: PathBuf,
    looked: Instant,
}

fn home() -> PathBuf {
    PathBuf::from(
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .unwrap_or_default(),
    )
}

pub(super) fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// The file remembering the vault last chosen, shared by every app.
fn memory() -> PathBuf {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"))
        .join("commonplace")
        .join("vault")
}

/// `[settings] vault`, which wins over any choice.
fn fixed(host: &Handle) -> Option<PathBuf> {
    to_json(host.settings())
        .get("vault")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map(expand)
}

fn place(fixed: Option<PathBuf>, memory: &Path) -> Place {
    if let Some(path) = fixed {
        return Place::Folder(path);
    }
    match fs::read_to_string(memory) {
        Ok(text) if !text.trim().is_empty() => {
            let chosen = PathBuf::from(text.trim_end_matches(['\r', '\n']));
            if chosen.is_dir() {
                Place::Folder(chosen)
            } else {
                Place::Missing(chosen)
            }
        },
        _ => Place::Folder(home().join("Commonplace")),
    }
}

fn remember(memory: &Path, root: &Path) -> io::Result<()> {
    if let Some(folder) = memory.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(memory, root.display().to_string())
}

/// Why `root` can't be a vault: a whole disk or home folder, whose every
/// note would be indexed and kept in history.
fn refusal(root: &Path) -> Option<&'static str> {
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let home = home();
    let home = home.canonicalize().unwrap_or(home);
    (real.parent().is_none() || real == home)
        .then_some("That is a whole disk or home folder. Choose a folder inside it.")
}

/// Whether nothing is in `root` but what Finder leaves there. Any other
/// hidden file counts: it may stand for a note not downloaded yet.
fn is_empty(root: &Path) -> bool {
    fs::read_dir(root).is_ok_and(|mut entries| {
        entries.all(|entry| entry.is_ok_and(|entry| entry.file_name() == ".DS_Store"))
    })
}

/// Gives a vault that is not there yet, or an empty folder, the starting
/// layout.
pub(super) fn prepare(root: &Path) -> Result<(), crate::Error> {
    if !root.exists() || is_empty(root) {
        actions::starter(root)?;
    }
    Ok(())
}

impl Provider {
    fn memory(&self) -> PathBuf {
        #[cfg(test)]
        if let Some(memory) = &self.memory {
            return memory.clone();
        }
        memory()
    }

    /// Opens the vault this provider starts with, or says it is missing.
    pub(super) fn open_first(&mut self, host: &Handle) {
        match place(fixed(host), &self.memory()) {
            Place::Folder(root) => self.open(host, root),
            Place::Missing(path) => {
                self.reason = Some(format!("{} is not there", path.display()));
                self.missing = Some(Missing {
                    path,
                    looked: Instant::now(),
                });
            },
        }
    }

    /// Opens a missing vault once its folder is back.
    pub(super) fn look_for_missing(&mut self, host: &Handle) {
        let Some(missing) = &mut self.missing else {
            return;
        };
        if missing.looked.elapsed() < RETRY {
            return;
        }
        missing.looked = Instant::now();
        if missing.path.is_dir() {
            let root = missing.path.clone();
            self.open(host, root);
            self.publish(host);
        }
    }

    /// The summary's `missing`: the chosen folder that is not there.
    pub(super) fn missing_path(&self) -> Option<String> {
        self.missing
            .as_ref()
            .map(|missing| missing.path.display().to_string())
    }

    /// Opens the vault a person chose and remembers it. One that does not
    /// open leaves the vault before it open.
    pub(super) fn choose(&mut self, host: &Handle, root: &Path) -> Result<(), String> {
        if let Some(problem) = refusal(root) {
            return Err(problem.to_string());
        }
        if self.importing() {
            return Err("An import is going. Choose again once it ends.".to_string());
        }
        #[cfg(feature = "history")]
        if self
            .vault
            .as_ref()
            .is_some_and(super::VaultSession::wiki_held)
        {
            return Err("A wiki run is going. Choose again once it ends.".to_string());
        }
        self.flush(host, true);
        if !self.pending.is_empty() {
            return Err(
                "Some edits could not be saved yet. Choose again once they are.".to_string(),
            );
        }
        let before = self.vault.as_ref().map(|vault| vault.root().to_path_buf());
        let missing = self.missing.take();
        self.open(host, root.to_path_buf());
        let Some(vault) = &self.vault else {
            let problem = self.reason.take();
            if let Some(before) = before {
                self.open(host, before);
            } else {
                self.reason.clone_from(&problem);
                self.missing = missing;
            }
            return Err(problem.unwrap_or_else(|| "it did not open".to_string()));
        };
        // With a vault in the settings, another is only for this launch.
        if fixed(host).is_none()
            && let Err(problem) = remember(&self.memory(), vault.root())
        {
            return Err(format!(
                "It is open, but the choice could not be kept for the next launch: {problem}"
            ));
        }
        Ok(())
    }

    /// Answers `open_vault`.
    pub(super) fn open_vault(&mut self, host: &Handle, from: &str, reply: &Value, path: &str) {
        // Which folder is the vault is a person's choice, never an agent's.
        let done = if self.automated(from) {
            Err("only [settings] editors may open a vault".to_string())
        } else {
            self.choose(host, &expand(path))
        };
        super::send(
            host,
            from,
            json!({ "reply": reply, "action": "open_vault", "ok": done.is_ok(), "error": done.err() }),
        );
        self.publish(host);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use {
        super::{
            super::tests::{ask, host_with, last},
            *,
        },
        moonframe_providers::Native,
        serde_json::json,
    };

    fn chooser(extra: Value) -> Value {
        let mut settings = json!({ "vault": "", "writers": ["shell"], "editors": ["shell"] });
        if let (Some(settings), Some(extra)) = (settings.as_object_mut(), extra.as_object()) {
            settings.extend(extra.clone());
        }
        settings
    }

    #[test]
    fn a_chosen_vault_is_remembered_and_waited_for() {
        let temp = tempfile::tempdir().unwrap();
        let temp = temp.path().canonicalize().unwrap();
        let memory = temp.join("data/commonplace/vault");
        let chosen = temp.join("iCloud Drive/My notes");
        fs::create_dir_all(&chosen).unwrap();
        // Finder's own file leaves the folder an empty one.
        fs::write(chosen.join(".DS_Store"), "").unwrap();
        remember(&memory, &chosen).unwrap();
        fs::rename(&chosen, temp.join("away")).unwrap();

        // Gone: said so, and no other vault made or opened.
        let (host, seen) = host_with(&temp.join("Vault"), chooser(json!({})));
        let mut provider = Provider::default();
        provider.memory = Some(memory.clone());
        provider.start(&host).unwrap();
        let summary = last(&seen, "app", |_| true).unwrap();
        assert_eq!(summary["available"], false);
        assert_eq!(summary["missing"], chosen.display().to_string());
        assert!(provider.vault.is_none() && !chosen.exists());

        // Back: it opens by itself, with the starting layout as it was empty.
        fs::rename(temp.join("away"), &chosen).unwrap();
        provider.missing.as_mut().unwrap().looked -= RETRY;
        provider.tick(&host);
        let summary = last(&seen, "app", |_| true).unwrap();
        assert_eq!(summary["available"], true, "{summary}");
        assert!(summary.get("missing").is_none_or(Value::is_null));
        assert!(chosen.join("notes/Welcome.md").exists());

        // Another choice, of notes that are already there: opened as they are.
        let other = temp.join("Other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("Mine.md"), "# Mine\n").unwrap();
        ask(
            &mut provider,
            &host,
            "shell",
            json!({ "open_vault": other.display().to_string(), "id": "v" }),
        );
        let answer = last(&seen, "shell", |msg| msg["reply"] == "v").unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        assert!(!other.join("notes").exists());
        assert_eq!(place(None, &memory), Place::Folder(other.clone()));

        // One that does not open leaves this one open, and remembered.
        let file = temp.join("file.md");
        fs::write(&file, "").unwrap();
        for wrong in [file.display().to_string(), "/".to_string(), "~".to_string()] {
            ask(
                &mut provider,
                &host,
                "shell",
                json!({ "open_vault": wrong, "id": "w" }),
            );
            let answer = last(&seen, "shell", |msg| msg["reply"] == "w").unwrap();
            assert_eq!(answer["ok"], false, "{answer}");
            assert!(answer["error"].is_string());
            assert_eq!(provider.vault.as_ref().unwrap().root(), other);
        }
        assert_eq!(place(None, &memory), Place::Folder(other));
    }

    #[test]
    fn a_vault_in_the_settings_wins_over_the_choice() {
        let temp = tempfile::tempdir().unwrap();
        let memory = temp.path().join("vault");
        remember(&memory, temp.path()).unwrap();
        let fixed = temp.path().join("Fixed");
        assert_eq!(place(Some(fixed.clone()), &memory), Place::Folder(fixed));
        assert_eq!(
            place(None, &temp.path().join("none")),
            Place::Folder(home().join("Commonplace"))
        );
    }
}
