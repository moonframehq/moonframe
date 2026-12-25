//! What stays across launches: the user's answer, the look they picked, and
//! what each chat searched for. Never what was found, which is read again.

use {
    serde::{Deserialize, Serialize},
    std::{fs, io::Write as _, path::PathBuf},
};

/// How many chats' searches are kept.
const MOST: usize = 200;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Kept {
    #[serde(skip)]
    file: PathBuf,
    /// The app's agents may read.
    pub allowed: bool,
    /// Turned off by the user in Settings.
    pub off: bool,
    pub look: Look,
    /// Each chat's by its window, the latest last.
    boards: Vec<Searched>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Look {
    #[default]
    Comfortable,
    Console,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Searched {
    pub window: String,
    pub queries: Vec<String>,
    pub pick: Option<i64>,
}

impl Kept {
    /// One that can't be read allows nobody: the user is asked again.
    pub fn read(file: PathBuf) -> Self {
        let kept: Self = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { file, ..kept }
    }

    pub fn write(&self) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("{}: {error}", self.file.display());
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let part = self.file.with_extension("part");
        let _ = fs::remove_file(&part);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        // What was searched for is the user's alone.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let text = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        options
            .open(&part)
            .and_then(|mut file| file.write_all(&text))
            .and_then(|()| fs::rename(&part, &self.file))
            .map_err(failed)
    }

    pub fn board(&self, window: &str) -> Option<&Searched> {
        self.boards.iter().find(|board| board.window == window)
    }

    pub fn keep(&mut self, board: Searched) {
        self.forget(&board.window);
        self.boards.push(board);
        let over = self.boards.len().saturating_sub(MOST);
        self.boards.drain(..over);
    }

    pub fn forget(&mut self, window: &str) {
        self.boards.retain(|board| board.window != window);
    }

    pub fn forget_all(&mut self) {
        self.boards.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_back_and_only_the_latest_chats_stay() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/msgvault.json");
        let mut kept = Kept::read(file.clone());
        assert!(!kept.allowed);
        kept.allowed = true;
        kept.look = Look::Console;
        for number in 0..=MOST {
            kept.keep(Searched {
                window: format!("window-{number}"),
                queries: vec!["a".to_owned()],
                pick: Some(4),
            });
        }
        kept.write().unwrap();
        let again = Kept::read(file.clone());
        assert!(again.allowed && again.look == Look::Console);
        assert!(again.board("window-0").is_none());
        assert_eq!(again.board("window-1").unwrap().pick, Some(4));
        fs::write(&file, "{ broken").unwrap();
        assert!(!Kept::read(file).allowed);
    }
}
