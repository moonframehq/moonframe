//! The app as an agent changes it: which folders the window runs on, the
//! one an agent writes in, where it works, and the command that checks the
//! app. The host sets it once at launch, as it alone knows its folders:
//! a provider's own folder may be the toolbox's, under another app.

use {
    moonframe_core::entries::Entries,
    std::{
        path::{Path, PathBuf},
        sync::OnceLock,
    },
};

/// What an agent needs to know to change the running app.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Editable {
    /// The app's name for people.
    pub title: String,
    /// The folders the window runs on, lowest first, each with what it is:
    /// `toolbox`, `package`, `app`, `user`; `entry:<namespace>:<id>` names a
    /// selected user miniapp source, not a precedence layer.
    pub layers: Vec<(String, PathBuf)>,
    /// The app's own folder: its `main.luau`, mods and style.
    pub app: PathBuf,
    /// Where an agent writes: `app` when it is someone's source, else the
    /// user's folder laid over it, whose files win at the same path.
    pub writable: PathBuf,
    /// Where an agent works: the repository holding `writable`, else it.
    pub workdir: PathBuf,
    /// The command that loads the app headlessly, as the window does, and
    /// reports problems; a shell runs it.
    pub check: String,
    /// The app's own command line on the same folders, which its subcommands
    /// follow (`mod link`); none when the host has a check of its own.
    pub command: Option<String>,
    /// What the host adds about changing it (`Moonframe::agent_guide`).
    pub guide: Option<String>,
    /// Where the app keeps state of its own, its profile's if it has one.
    pub state: Option<PathBuf>,
}

impl Editable {
    /// Whether an agent writing in `writable` writes over another folder's
    /// files rather than in the app's own source.
    pub fn overlay(&self) -> bool {
        self.writable != self.app
    }

    /// The same with its paths [`readable`], for what an agent is told.
    #[must_use]
    pub fn readable(&self) -> Self {
        let layers = self.layers.iter();
        Self {
            layers: layers
                .map(|(role, path)| (role.clone(), readable(path)))
                .collect(),
            app: readable(&self.app),
            writable: readable(&self.writable),
            workdir: readable(&self.workdir),
            state: self.state.as_deref().map(readable),
            ..self.clone()
        }
    }

    /// The toolbox under the app: the components it may copy and change.
    pub fn toolbox(&self) -> Option<&Path> {
        self.layers
            .iter()
            .find(|(role, _)| role == "toolbox")
            .map(|(_, path)| path.as_path())
    }
}

static EDITABLE: OnceLock<Editable> = OnceLock::new();

/// Says what an agent changing this app needs to know; set once, at launch.
pub fn set_editable(editable: Editable) {
    let _ = EDITABLE.set(editable);
}

/// The app as an agent changes it, once the host said.
pub fn editable() -> Option<&'static Editable> {
    EDITABLE.get()
}

/// `path` as a person or an agent's tools read it: without the `\\?\` that
/// Windows puts before a resolved one, after which `/` separates nothing.
pub fn readable(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(plain) if cfg!(windows) && plain.get(1..3) == Some(r":\") => PathBuf::from(plain),
        _ => path.to_owned(),
    }
}

static ENTRIES: OnceLock<Entries> = OnceLock::new();

/// Hands native providers the app's entries, for the windows they add; set
/// once, at launch.
pub fn set_entries(entries: Entries) {
    let _ = ENTRIES.set(entries);
}

/// The app's entries, once the host said.
pub fn entries() -> Option<Entries> {
    ENTRIES.get().cloned()
}

/// The git repository holding `folder`, if any.
pub fn repository(folder: &Path) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_owned)
}
