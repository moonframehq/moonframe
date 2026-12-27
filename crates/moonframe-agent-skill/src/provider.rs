//! The provider: where the skill goes, whether to offer it, and what mods ask.

use {
    crate::{
        copy::{self, Found},
        watch::Watch,
    },
    moonframe_core::Data,
    moonframe_providers::{Editable, Handle, Mods, Native, to_json},
    serde_json::{Value, json},
    std::{
        fs::{self, File},
        path::{Path, PathBuf},
    },
};

/// The folders agents read skills from, in the user's home.
const PLACES: &[Place] = &[
    Place {
        id: "claude",
        name: "Claude Code",
        folder: ".claude/skills",
    },
    Place {
        id: "agents",
        name: "Codex and others",
        folder: ".agents/skills",
    },
];

struct Place {
    id: &'static str,
    name: &'static str,
    folder: &'static str,
}

pub fn native() -> Box<dyn Native> {
    Box::new(AgentSkill::new(Folders::of_the_app()))
}

/// What the provider reads and writes outside its own folder.
#[derive(Default)]
struct Folders {
    home: Option<PathBuf>,
    /// The user's folder of the app, where its packages are listed.
    user: Option<PathBuf>,
    /// What holds the app and all it ships: a package linked from there is
    /// not one the user made.
    shipped: Option<PathBuf>,
    /// There once the user answered the offer.
    answered: Option<PathBuf>,
    /// Locked while the copies change: the app's other processes and
    /// profiles share them.
    lock: Option<PathBuf>,
    /// The digest of the skill for which the user kept a copy they edited.
    keeps: Option<PathBuf>,
    /// Where copies they edited go when they take the app's instead.
    aside: Option<PathBuf>,
}

impl Folders {
    fn of_the_app() -> Self {
        Self::of(moonframe_providers::editable())
    }

    fn of(app: Option<&Editable>) -> Self {
        // Lowest first: a profile's own folder is over the one it shares with
        // the starter.
        let user = app.and_then(|app| {
            let mut layers = app.layers.iter().rev();
            layers.find(|(role, _)| role == "user")
        });
        let state = moonframe_packages::paths::state_dir();
        let own = match moonframe_providers::profile() {
            Some(profile) => format!("agent-skill-{profile}"),
            None => "agent-skill".to_owned(),
        };
        Self {
            home: std::env::home_dir().filter(|home| home.is_absolute()),
            user: user.map(|(_, path)| path.clone()),
            shipped: app
                .and_then(|app| app.toolbox())
                .and_then(Path::parent)
                .map(Path::to_owned),
            answered: Some(state.join(format!("{own}.answered"))),
            lock: Some(state.join("agent-skill.lock")),
            keeps: Some(state.join(format!("{own}.keeps"))),
            aside: Some(state.join(format!("{own}-edited"))),
        }
    }

    /// Waits for the turn to change the copies, until the file is dropped.
    fn lock(&self) -> Result<File, String> {
        let path = self.lock.as_ref().ok_or("no folder for the lock")?;
        let open = || {
            path.parent().map_or(Ok(()), fs::create_dir_all)?;
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)?;
            file.lock().map(|()| file)
        };
        open().map_err(|error: std::io::Error| format!("{}: {error}", path.display()))
    }

    /// Where the user's edited copy for the agents `id` goes: a name that
    /// nothing has.
    fn aside(&self, id: &str) -> Result<PathBuf, String> {
        let folder = self.aside.as_ref().ok_or("no folder to keep it in")?;
        (1..1000)
            .map(|number| folder.join(format!("{id}-{number}")))
            .find(|path| fs::symlink_metadata(path).is_err())
            .ok_or_else(|| format!("{} is full", folder.display()))
    }

    fn answered(&self) -> bool {
        self.answered.as_deref().is_some_and(Path::exists)
    }

    /// Whether the user linked a package of their own.
    fn made(&self) -> bool {
        let Some(user) = &self.user else {
            return false;
        };
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let shipped = self.shipped.as_deref().map(real);
        moonframe_packages::packages::linked_folders(user)
            .iter()
            .any(|folder| {
                let ours = shipped
                    .as_ref()
                    .is_some_and(|shipped| real(folder).starts_with(shipped));
                !ours && folder.is_dir()
            })
    }
}

struct AgentSkill {
    folders: Folders,
    writers: Mods,
    /// The skill's folder in the app, and its name.
    skill: Option<(PathBuf, String)>,
    error: Option<String>,
    /// Where the copy that was replaced last went.
    saved: Option<PathBuf>,
    /// Hears of a package being linked, until the offer is answered.
    watch: Option<Watch>,
}

impl AgentSkill {
    fn new(folders: Folders) -> Self {
        Self {
            folders,
            writers: Mods::default(),
            skill: None,
            error: None,
            saved: None,
            watch: None,
        }
    }

    /// Where the copy for the agents of `place` goes.
    fn target(&self, place: &Place) -> Option<PathBuf> {
        let (_, name) = self.skill.as_ref()?;
        Some(self.folders.home.as_ref()?.join(place.folder).join(name))
    }

    /// Whether the app's skill is another than the one the copy at `target`
    /// is from. Not so for one from a newer version: that app has the newer.
    fn changed(&self, target: &Path) -> bool {
        let Some((source, _)) = &self.skill else {
            return false;
        };
        copy::mark(target).is_some_and(|mark| {
            !newer(&mark.version, env!("CARGO_PKG_VERSION"))
                && copy::shipped(source).is_ok_and(|ours| ours != mark.wrote)
        })
    }

    /// Replaces the copies that are as the app left them, where its skill
    /// changed since. One the user edited is only said to be behind.
    fn update(&self) -> Result<(), String> {
        let _turn = self.folders.lock()?;
        let mut problems = Vec::new();
        for target in PLACES.iter().filter_map(|place| self.target(place)) {
            let done = copy::recover(&target).and_then(|()| match copy::find(&target) {
                Found::Installed(version)
                    if self.changed(&target) || newer(env!("CARGO_PKG_VERSION"), &version) =>
                {
                    self.install(&target)
                },
                _ => Ok(()),
            });
            problems.extend(done.err());
        }
        if problems.is_empty() {
            return Ok(());
        }
        Err(problems.join("\n"))
    }

    /// Hears of packages from now on, while there is still an offer to make.
    fn follow(&mut self, host: &Handle) {
        if self.skill.is_none() || self.folders.answered() {
            self.watch = None;
            return;
        }
        if self.watch.is_none()
            && let Some(user) = &self.folders.user
        {
            let host = host.clone();
            self.watch = Watch::new(user, move || host.wake());
        }
    }

    fn install(&self, target: &Path) -> Result<(), String> {
        let Some((source, _)) = &self.skill else {
            return Err("this build has no skill for agents".to_owned());
        };
        copy::install(source, target, env!("CARGO_PKG_VERSION"))
    }

    /// Does what `message` asks, and says whether it answers the offer.
    fn act(&mut self, message: &Value) -> Result<bool, String> {
        if message["look"] == true {
            return Ok(false);
        }
        if message["decline"] == true {
            return Ok(true);
        }
        let _turn = self.folders.lock()?;
        if let Some(ids) = message["install"].as_array() {
            // One that fails does not keep the others from it.
            let mut problems = Vec::new();
            for id in ids {
                let done = self.named(id).and_then(|target| self.install(&target));
                problems.extend(done.err());
            }
            return if problems.is_empty() {
                Ok(true)
            } else {
                Err(problems.join("\n"))
            };
        }
        if message["keep"] == true {
            self.keep()?;
            return Ok(true);
        }
        if let Some(ids) = message["replace"].as_array() {
            for id in ids {
                self.replace(id)?;
            }
            return Ok(true);
        }
        if !message["remove"].is_null() {
            copy::remove(&self.named(&message["remove"])?)?;
            return Ok(true);
        }
        Err(format!("not something `agent_skill` does: {message}"))
    }

    /// The user takes the app's skill over the copy they edited.
    fn replace(&mut self, id: &Value) -> Result<(), String> {
        let target = self.named(id)?;
        let Some((source, _)) = &self.skill else {
            return Err("this build has no skill for agents".to_owned());
        };
        let aside = self.folders.aside(id.as_str().unwrap_or_default())?;
        if copy::replace(source, &target, env!("CARGO_PKG_VERSION"), &aside)? {
            self.saved = Some(aside);
        }
        Ok(())
    }

    /// The user keeps what they edited, until the app's skill changes again.
    fn keep(&self) -> Result<(), String> {
        let (Some((source, _)), Some(file)) = (&self.skill, &self.folders.keeps) else {
            return Ok(());
        };
        let ours = copy::shipped(source)?;
        let parent = file.parent().map_or(Ok(()), fs::create_dir_all);
        parent
            .and_then(|()| fs::write(file, ours))
            .map_err(|error| format!("{}: {error}", file.display()))
    }

    fn keeps(&self) -> bool {
        let (Some((source, _)), Some(file)) = (&self.skill, &self.folders.keeps) else {
            return false;
        };
        fs::read_to_string(file).is_ok_and(|kept| copy::shipped(source) == Ok(kept))
    }

    fn named(&self, id: &Value) -> Result<PathBuf, String> {
        PLACES
            .iter()
            .find(|place| id == place.id)
            .and_then(|place| self.target(place))
            .ok_or_else(|| format!("no folder for the agents {id}"))
    }

    fn answer(&self) {
        let Some(file) = &self.folders.answered else {
            return;
        };
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(file, ""));
        if let Err(error) = written {
            tracing::warn!("{}: {error}", file.display());
        }
    }

    fn published(&self) -> Value {
        let (mut missing, mut behind) = (true, false);
        let places: Vec<Value> = PLACES
            .iter()
            .filter_map(|place| {
                let target = self.target(place)?;
                let state = match copy::find(&target) {
                    Found::Missing => "missing",
                    Found::Installed(_) => "installed",
                    Found::Yours => "yours",
                };
                missing &= state == "missing";
                let changed = state == "yours" && self.changed(&target);
                behind |= changed;
                let (_, name) = self.skill.as_ref()?;
                Some(json!({
                    "id": place.id, "name": place.name, "state": state,
                    "changed": changed,
                    "path": format!("~/{}/{name}", place.folder),
                }))
            })
            .collect();
        let available = !places.is_empty();
        json!({
            "available": available,
            "offer": available && missing && !self.folders.answered() && self.folders.made(),
            "update": behind && !self.keeps(),
            "places": places,
            "saved": self.saved,
            "error": self.error,
        })
    }
}

/// Whether version `ours` comes after `theirs`. What can't be read does not.
fn newer(ours: &str, theirs: &str) -> bool {
    let read = |version: &str| -> Option<Vec<u64>> {
        let plain = version.split(['-', '+']).next()?;
        plain.split('.').map(|part| part.parse().ok()).collect()
    };
    match (read(ours), read(theirs)) {
        (Some(ours), Some(theirs)) => ours > theirs,
        _ => false,
    }
}

impl Native for AgentSkill {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.writers = Mods::from_settings(host.settings(), "writers");
        let settings = to_json(host.settings());
        let name = settings["skill"]
            .as_str()
            .filter(|name| moonframe_packages::packages::valid_name(name))
            .ok_or("name the skill's folder: `skill` in [settings]")?;
        let source = host.dir().join(name);
        if source.join("SKILL.md").is_file() {
            self.skill = Some((source, name.to_owned()));
        }
        if let Err(problem) = self.update() {
            tracing::warn!("the agent skill was not updated: {problem}");
        }
        self.follow(host);
        host.publish_json(&self.published());
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    /// The user's packages changed.
    fn tick(&mut self, host: &Handle) {
        self.follow(host);
        host.publish_json(&self.published());
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The host's own news.
        if from.is_empty() {
            return;
        }
        if !self.writers.allows(from) {
            tracing::warn!("{from} may not install the agent skill");
            return;
        }
        let message = to_json(&message);
        match self.act(&message) {
            Ok(answered) => {
                if answered {
                    self.answer();
                }
                // A look keeps what went wrong before it on screen.
                if message["look"] != true {
                    self.error = None;
                }
            },
            Err(problem) => self.error = Some(problem),
        }
        self.follow(host);
        host.publish_json(&self.published());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "provider/tests.rs"]
mod tests;
