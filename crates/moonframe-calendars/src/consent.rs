//! Who the user lets read their calendars: each mod by name, and the app's
//! agents as one. Kept in the app's state folder, one file per app. A mod's
//! name can be used again (`window-7`, once its folder is gone), so a yes is
//! kept with which mod had the name.

use {
    moonframe_connections::{Reader, Who as Reads},
    serde::{Deserialize, Serialize},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

/// How long after a no the user is left alone.
const AGAIN: Duration = Duration::from_secs(10);
/// How many times one reader may be told no, before the next launch.
const MOST_ASKED: u32 = 3;

/// A reader: a mod by its name, or the app's agents.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Who {
    Agents,
    Mod(String),
}

impl Who {
    /// The mod a message came from, whichever copy or part of it sent it:
    /// `window-7#shown/week-calendar#c` is `window-7`, whose code it runs.
    pub fn sender(from: &str) -> Self {
        let name = moonframe_core::agent_mod(from);
        Self::Mod(name.split('#').next().unwrap_or(name).to_owned())
    }
}

impl From<Reads> for Who {
    fn from(who: Reads) -> Self {
        match who {
            Reads::Agents => Self::Agents,
            Reads::Part(name) => Self::Mod(name),
        }
    }
}

impl From<Who> for Reads {
    fn from(who: Who) -> Self {
        match who {
            Who::Agents => Self::Agents,
            Who::Mod(name) => Self::Part(name),
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    agents: bool,
    /// By name, which mod it was: [`Identify`].
    #[serde(default)]
    mods: BTreeMap<String, String>,
    /// Turned off by the user in Settings, which stands across launches.
    #[serde(default)]
    agents_off: bool,
    #[serde(default)]
    mods_off: BTreeSet<String>,
}

/// Which mod has a name now, if one does.
pub(crate) type Identify = Box<dyn Fn(&str) -> Option<String> + Send>;

pub(crate) struct Consent {
    file: PathBuf,
    identify: Identify,
    kept: Kept,
    /// Who was told no in this run: how often, and when last.
    refused: BTreeMap<Who, (u32, Instant)>,
}

impl Consent {
    pub fn read(file: PathBuf, identify: Identify) -> Self {
        // One that cannot be read allows nobody: the user is asked again.
        let kept = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            identify,
            kept,
            refused: BTreeMap::new(),
        }
    }

    pub fn allows(&self, who: &Who) -> bool {
        match who {
            Who::Agents => self.kept.agents,
            Who::Mod(name) => (self.kept.mods.get(name))
                .is_some_and(|which| (self.identify)(name).as_ref() == Some(which)),
        }
    }

    /// Which reader `who` is now: nothing if it is gone.
    pub fn identity(&self, who: &Who) -> Option<String> {
        match who {
            Who::Agents => Some(String::new()),
            Who::Mod(name) => (self.identify)(name),
        }
    }

    pub fn refused(&self, who: &Who) -> bool {
        self.refused.contains_key(who) || self.is_off(who)
    }

    /// Whether the user turned `who` off in Settings.
    pub fn is_off(&self, who: &Who) -> bool {
        match who {
            Who::Agents => self.kept.agents_off,
            Who::Mod(name) => self.kept.mods_off.contains(name),
        }
    }

    /// Who was let read, and who was turned off since; the agents first.
    pub fn readers(&self) -> Vec<Reader> {
        let agents =
            (self.kept.agents || self.kept.agents_off).then_some((Who::Agents, self.kept.agents));
        // Not one whose mod is gone: another may have its name by now.
        let on = (self.kept.mods.iter())
            .filter(|(name, which)| (self.identify)(name).as_ref() == Some(*which))
            .map(|(name, _)| (name, true));
        let off = self.kept.mods_off.iter().map(|name| (name, false));
        let mut mods: Vec<_> = on.chain(off).collect();
        mods.sort();
        let mods = mods
            .into_iter()
            .map(|(name, allowed)| (Who::Mod(name.clone()), allowed));
        agents
            .into_iter()
            .chain(mods)
            .map(|(who, allowed)| Reader {
                who: who.into(),
                allowed,
            })
            .collect()
    }

    /// The user turns `who` on or off in Settings.
    pub fn turn(&mut self, who: &Who, on: bool) -> Result<(), String> {
        match who {
            Who::Agents => (self.kept.agents, self.kept.agents_off) = (on, !on),
            Who::Mod(name) if on => {
                let which = (self.identify)(name).ok_or("this window is not here any more")?;
                self.kept.mods_off.remove(name);
                self.kept.mods.insert(name.clone(), which);
            },
            Who::Mod(name) => {
                self.kept.mods.remove(name);
                self.kept.mods_off.insert(name.clone());
            },
        }
        self.refused.remove(who);
        self.write()
    }

    /// Whether the user may be asked about `who` once more.
    pub fn may_ask(&self, who: &Who) -> bool {
        self.refused
            .get(who)
            .is_none_or(|(times, last)| *times < MOST_ASKED && last.elapsed() >= AGAIN)
    }

    pub fn answered(&mut self, who: &Who, yes: bool) -> Result<(), String> {
        if yes {
            return self.turn(who, true);
        }
        let refused = self
            .refused
            .entry(who.clone())
            .or_insert((0, Instant::now()));
        *refused = (refused.0 + 1, Instant::now());
        Ok(())
    }

    /// The user disconnects in Settings: nobody may read any more, and each
    /// is a stranger again.
    pub fn forget(&mut self) -> Result<(), String> {
        self.kept = Kept::default();
        self.write()
    }

    /// `who`, or every reader, gives up what it was let read. Whom the user
    /// turned off stays off: a reader must not clear a no by itself.
    pub fn revoke(&mut self, who: Option<&Who>) -> Result<(), String> {
        match who {
            None => {
                self.kept.agents = false;
                self.kept.mods.clear();
            },
            Some(Who::Agents) => self.kept.agents = false,
            Some(Who::Mod(name)) => {
                self.kept.mods.remove(name);
            },
        }
        self.write()
    }

    fn write(&self) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("cannot keep the answer: {error}");
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let text = serde_json::to_string_pretty(&self.kept).map_err(|error| error.to_string())?;
        let fresh = self.file.with_extension("new");
        fs::write(&fresh, text).map_err(failed)?;
        fs::rename(&fresh, &self.file).map_err(failed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(file: PathBuf) -> Consent {
        Consent::read(file, Box::new(|name| Some(format!("the first {name}"))))
    }

    #[test]
    fn a_later_window_of_the_same_name_is_a_stranger() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("calendars.json");
        let window = Who::sender("window-7");
        read(file.clone()).answered(&window, true).unwrap();
        let mut later = Consent::read(file.clone(), Box::new(|_| Some("the second".to_owned())));
        assert!(!later.allows(&window) && !later.refused(&window) && later.may_ask(&window));
        assert!(
            later.readers().is_empty(),
            "nor does Settings show it as allowed"
        );
        later.answered(&window, true).unwrap();
        assert!(later.allows(&window));
        let mut gone = Consent::read(file, Box::new(|_| None));
        assert!(!gone.allows(&window));
        assert!(gone.turn(&window, true).is_err());
    }

    #[test]
    fn a_yes_is_kept_for_that_reader_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/calendars.json");
        let planner = Who::sender("window-7#shown/week-calendar#c");
        assert_eq!(planner, Who::Mod("window-7".to_owned()));
        read(file.clone()).answered(&planner, true).unwrap();
        let mut again = read(file.clone());
        assert!(again.allows(&planner));
        assert!(!again.allows(&Who::Agents));
        // A mod of that name is not the agents.
        assert!(!again.allows(&Who::sender("agents")));
        again.revoke(None).unwrap();
        assert!(!read(file.clone()).allows(&planner));
        fs::write(&file, "{").unwrap();
        assert!(!read(file).allows(&planner));
    }

    #[test]
    fn one_turned_off_stays_listed_and_off_across_launches() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("calendars.json");
        let planner = Who::sender("window-7");
        let mut consent = read(file.clone());
        assert!(consent.readers().is_empty());
        consent.answered(&Who::Agents, true).unwrap();
        consent.answered(&planner, true).unwrap();
        consent.turn(&planner, false).unwrap();
        let mut again = read(file);
        assert!(!again.allows(&planner) && again.refused(&planner));
        let reader = |who, allowed| Reader { who, allowed };
        assert_eq!(again.readers(), [
            reader(Reads::Agents, true),
            reader(Reads::Part("window-7".to_owned()), false),
        ]);
        again.turn(&planner, true).unwrap();
        assert!(again.allows(&planner) && !again.is_off(&planner));
        again.turn(&planner, false).unwrap();
        // Neither it nor the agents can lift that.
        again.revoke(Some(&planner)).unwrap();
        again.revoke(None).unwrap();
        assert!(again.is_off(&planner) && !again.allows(&Who::Agents));
        again.forget().unwrap();
        assert!(again.readers().is_empty() && !again.refused(&planner));
    }

    #[test]
    fn a_no_is_not_asked_about_again_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut consent = read(dir.path().join("calendars.json"));
        assert!(consent.may_ask(&Who::Agents));
        consent.answered(&Who::Agents, false).unwrap();
        assert!(consent.refused(&Who::Agents) && !consent.may_ask(&Who::Agents));
        assert!(consent.may_ask(&Who::sender("window-1")));
    }
}
