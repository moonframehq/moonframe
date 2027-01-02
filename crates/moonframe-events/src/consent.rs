//! Who the user lets read the log: each window by name, and the app's agents
//! as one. One question covers all sources, and Settings turns one source off
//! for one reader. Kept in the app's state folder; a window's name can be used
//! again, so a yes is kept with which window had it.

use {
    moonframe_connections::{Reader, Who},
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

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct Grant {
    on: bool,
    /// Which window had the name as the user said yes.
    which: String,
    /// Sources turned off for it, which a later yes does not turn on.
    off: BTreeSet<String>,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Kept {
    agents: Grant,
    windows: BTreeMap<String, Grant>,
}

/// Which window has a name now, if one does.
pub(crate) type Identify = Box<dyn Fn(&str) -> Option<String> + Send>;

pub(crate) struct Consent {
    file: PathBuf,
    identify: Identify,
    kept: Kept,
    /// Who was told no in this run: how often, and when last.
    refused: BTreeMap<Who, (u32, Instant)>,
}

/// The window or mod a message came from, whichever copy or part of it sent
/// it: `window-7#shown/console-window#c` is `window-7`, whose code it runs.
pub(crate) fn sender(from: &str) -> Who {
    let name = moonframe_core::agent_mod(from);
    Who::Part(name.split('#').next().unwrap_or(name).to_owned())
}

impl Consent {
    pub fn read(file: PathBuf, identify: Identify) -> Self {
        // One that cannot be read allows nobody: the user is asked again.
        let kept = (fs::read_to_string(&file).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            identify,
            kept,
            refused: BTreeMap::new(),
        }
    }

    fn grant(&self, who: &Who) -> Option<&Grant> {
        match who {
            Who::Agents => Some(&self.kept.agents),
            Who::Part(name) => self.kept.windows.get(name),
        }
    }

    /// Which reader `who` is now: nothing if it is gone.
    pub fn identity(&self, who: &Who) -> Option<String> {
        match who {
            Who::Agents => Some(String::new()),
            Who::Part(name) => (self.identify)(name),
        }
    }

    pub fn allows(&self, who: &Who) -> bool {
        let same = |grant: &Grant| self.identity(who).as_ref() == Some(&grant.which);
        self.grant(who).is_some_and(|grant| grant.on && same(grant))
    }

    /// Whether `who`, if allowed, was not turned off for `source`.
    pub fn sees(&self, who: &Who, source: &str) -> bool {
        self.grant(who)
            .is_some_and(|grant| !grant.off.contains(source))
    }

    pub fn refused(&self, who: &Who) -> bool {
        self.refused.contains_key(who)
    }

    /// Whether the user may be asked about `who` once more.
    pub fn may_ask(&self, who: &Who) -> bool {
        self.refused
            .get(who)
            .is_none_or(|(times, last)| *times < MOST_ASKED && last.elapsed() >= AGAIN)
    }

    pub fn answered(&mut self, who: &Who, yes: bool) -> Result<(), String> {
        if !yes {
            let refused = (self.refused.entry(who.clone())).or_insert_with(|| (0, Instant::now()));
            *refused = (refused.0 + 1, Instant::now());
            return Ok(());
        }
        let which = self
            .identity(who)
            .ok_or("this window is not here any more")?;
        // Another window had the name: what was off for it says nothing here.
        let off = (self.grant(who))
            .filter(|grant| grant.which == which)
            .map(|grant| grant.off.clone());
        self.put(who, Grant {
            on: true,
            which,
            off: off.unwrap_or_default(),
        });
        self.refused.remove(who);
        self.write()
    }

    fn put(&mut self, who: &Who, grant: Grant) {
        match who {
            Who::Agents => self.kept.agents = grant,
            Who::Part(name) => drop(self.kept.windows.insert(name.clone(), grant)),
        }
    }

    /// Who may read `source`, and who was turned off for it; the agents first.
    pub fn readers(&self, source: &str) -> Vec<Reader> {
        let windows = self.kept.windows.keys().cloned().map(Who::Part);
        std::iter::once(Who::Agents)
            .chain(windows)
            // Not one whose window is gone: another may have its name by now.
            .filter(|who| self.allows(who))
            .map(|who| Reader {
                allowed: self.sees(&who, source),
                who,
            })
            .collect()
    }

    /// The user turns `who` on or off for `source` in Settings, which lists
    /// only those they had let read.
    pub fn turn(&mut self, who: &Who, source: &str, on: bool) -> Result<(), String> {
        if !self.allows(who) {
            return Err("this reader has not asked to read it yet".to_owned());
        }
        let mut grant = self.grant(who).cloned().unwrap_or_default();
        if on {
            grant.off.remove(source);
        } else {
            grant.off.insert(source.to_owned());
        }
        self.put(who, grant);
        self.write()
    }

    /// A source is there now. Whoever was turned off for all of the others
    /// was turned off for good, and does not get this one either.
    pub fn added(&mut self, source: &str, others: &[String]) -> Result<(), String> {
        if others.is_empty() {
            return Ok(());
        }
        let all = (self.kept.windows.values_mut()).chain([&mut self.kept.agents]);
        for grant in all.filter(|grant| others.iter().all(|one| grant.off.contains(one))) {
            grant.off.insert(source.to_owned());
        }
        self.write()
    }

    /// A source is gone; with the last one, nobody may read anything.
    pub fn removed(&mut self, source: &str, last: bool) -> Result<(), String> {
        if last {
            self.kept = Kept::default();
        }
        let all = (self.kept.windows.values_mut()).chain([&mut self.kept.agents]);
        for grant in all {
            grant.off.remove(source);
        }
        self.write()
    }

    /// `who`, or every reader, gives up what it was let read. What the user
    /// turned off stays off: a reader must not clear a no by itself.
    pub fn revoke(&mut self, who: Option<&Who>) -> Result<(), String> {
        match who {
            None => {
                let all = (self.kept.windows.values_mut()).chain([&mut self.kept.agents]);
                all.for_each(|grant| grant.on = false);
            },
            Some(who) => {
                if let Some(mut grant) = self.grant(who).cloned() {
                    grant.on = false;
                    self.put(who, grant);
                }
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

    fn read(file: &std::path::Path, which: &'static str) -> Consent {
        Consent::read(
            file.to_owned(),
            Box::new(move |name| Some(format!("{which} {name}"))),
        )
    }

    #[test]
    fn a_yes_is_kept_for_that_very_window_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("state/events.json");
        let window = sender("window-7#shown/console-window#c");
        assert_eq!(window, Who::Part("window-7".to_owned()));
        read(&file, "first").answered(&window, true).unwrap();
        let again = read(&file, "first");
        assert!(again.allows(&window) && !again.allows(&Who::Agents));
        assert!(!again.allows(&sender("window-8")));
        // A mod of that name is not the agents.
        assert!(!again.allows(&sender("agents")));
        let later = read(&file, "second");
        assert!(!later.allows(&window) && later.readers("a").is_empty());
        fs::write(&file, "{").unwrap();
        assert!(!read(&file, "first").allows(&window));
    }

    #[test]
    fn a_source_is_turned_off_for_one_reader_and_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("events.json");
        let window = sender("window-7");
        let mut consent = read(&file, "first");
        assert!(consent.turn(&window, "a", true).is_err(), "it never asked");
        consent.answered(&window, true).unwrap();
        consent.turn(&window, "a", false).unwrap();
        let mut again = read(&file, "first");
        assert!(!again.sees(&window, "a") && again.sees(&window, "b"));
        assert!(!again.readers("a")[0].allowed && again.readers("b")[0].allowed);
        // Giving it up and asking anew turns nothing on.
        again.revoke(Some(&window)).unwrap();
        assert!(!again.allows(&window));
        again.answered(&window, true).unwrap();
        assert!(!again.sees(&window, "a"));
        // Off for all there were, so off for what comes.
        again.added("b", &["a".to_owned()]).unwrap();
        assert!(!again.sees(&window, "b"));
        again.turn(&window, "b", true).unwrap();
        again.added("c", &["a".to_owned(), "b".to_owned()]).unwrap();
        assert!(again.sees(&window, "c"));
        again.removed("a", true).unwrap();
        assert!(!again.allows(&window));
    }

    #[test]
    fn a_no_is_not_asked_about_again_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut consent = read(&dir.path().join("events.json"), "first");
        assert!(consent.may_ask(&Who::Agents));
        consent.answered(&Who::Agents, false).unwrap();
        assert!(consent.refused(&Who::Agents) && !consent.may_ask(&Who::Agents));
        assert!(consent.may_ask(&sender("window-1")));
    }
}
