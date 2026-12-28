//! Plugins that do the same job, as their `moonframe.toml` says:
//!
//! ```toml
//! [plugin]
//! provides = ["memory"]
//! ```
//!
//! Two may both be on, but the user is told as the second turns on: agents
//! would be given both, and what one keeps the other does not know.

use {
    super::{
        super::{Contents, manifest},
        DECLINED, Plugin,
        bundled::title_case,
        installed_with,
    },
    std::path::{Path, PathBuf},
};

/// A plugin that is on and does the job another one does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rival {
    pub id: String,
    pub title: String,
    /// The job: `memory`.
    pub job: String,
}

/// The plugins on in `own` that do a job the installed plugin `id` does, on
/// itself or not; `shipped` are those the app ships turned on. One the app
/// needs is none: the user can't choose.
pub fn rivals(own: &Path, shipped: &[PathBuf], id: &str) -> Result<Vec<Rival>, String> {
    let plugins = installed_with(own, shipped)?;
    let Some(folder) = (plugins.iter().find(|one| one.id == id)).map(|one| &one.folder) else {
        return Ok(Vec::new());
    };
    let jobs = manifest::plugin(folder)?.unwrap_or_default().provides;
    Ok(beside(&plugins, id, &jobs))
}

/// Asked of a plugin before it is installed: once it is, it runs, and may
/// already speak to a chat.
pub struct Meets<'a> {
    /// The plugins the app ships turned on.
    pub on: &'a [PathBuf],
    /// Given those that are on and do the same job; false installs nothing.
    pub ask: &'a dyn Fn(Vec<Rival>) -> bool,
}

impl Meets<'_> {
    /// Asks about what `contents`, to be installed in `own` as `id`, meets
    /// there.
    pub(super) fn agree(&self, own: &Path, id: &str, contents: &Contents) -> Result<(), String> {
        if contents.provides.is_empty() {
            return Ok(());
        }
        let met = beside(&installed_with(own, self.on)?, id, &contents.provides);
        if met.is_empty() || (self.ask)(met) {
            return Ok(());
        }
        Err(DECLINED.to_owned())
    }
}

/// Those of `plugins` that are on and do one of `jobs`, but for `id` itself.
pub(super) fn beside(plugins: &[Plugin], id: &str, jobs: &[String]) -> Vec<Rival> {
    let others = (plugins.iter())
        .filter(|one| one.id != id && one.enabled && !one.needed && one.problem.is_none());
    others
        .filter_map(|one| {
            let meta = manifest::plugin(&one.folder).ok()??;
            let job = jobs.iter().find(|job| meta.provides.contains(job))?;
            Some(Rival {
                id: one.id.clone(),
                title: (meta.title.filter(|text| super::fits(text, super::TITLE)))
                    .unwrap_or_else(|| super::printable(&title_case(&one.name))),
                job: job.clone(),
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{
            super::{bundled, install, install_with, installed, set_enabled_with},
            *,
        },
        std::{cell::Cell, fs},
    };

    fn plugin(dir: &Path, name: &str, manifest: &str) -> PathBuf {
        let folder = dir.join("app/plugins").join(name);
        fs::create_dir_all(folder.join("mods").join(name)).unwrap();
        let main = folder.join("mods").join(name).join("main.luau");
        fs::write(main, "return mod {}").unwrap();
        fs::write(folder.join("moonframe.toml"), manifest).unwrap();
        folder
    }

    #[test]
    fn two_that_do_one_job_are_rivals_while_both_are_on() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let memory = "[plugin]\ntitle = 'Memories'\nprovides = ['memory']\n";
        let on = [plugin(dir.path(), "memories", memory)];
        let others = [
            plugin(dir.path(), "brain", "[plugin]\nprovides = ['memory']\n"),
            plugin(dir.path(), "clock", "[plugin]\nprovides = ['time']\n"),
            plugin(dir.path(), "plain", "[plugin]\n"),
        ];
        for listing in bundled(&others) {
            install(&own, &[], &listing, &|_| true).unwrap();
        }
        let of = |id: &str| rivals(&own, &on, id).unwrap();
        assert_eq!(of("bundled/brain"), [Rival {
            id: "bundled/memories".to_owned(),
            title: "Memories".to_owned(),
            job: "memory".to_owned(),
        }]);
        assert_eq!(of("bundled/memories")[0].title, "Brain");
        for id in ["bundled/clock", "bundled/plain", "bundled/gone"] {
            assert!(of(id).is_empty(), "{id}");
        }
        set_enabled_with(&own, &on, "bundled/memories", false).unwrap();
        assert!(of("bundled/brain").is_empty());
        // One that is off hears of the one it would join.
        assert_eq!(of("bundled/memories").len(), 1);
    }

    #[test]
    fn one_is_asked_about_before_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let own = dir.path().join("own");
        let provides = "[plugin]\nprovides = ['memory']\n";
        let on = [plugin(dir.path(), "memories", provides)];
        let brain = [plugin(dir.path(), "brain", provides)];
        let plain = [plugin(dir.path(), "plain", "[plugin]\n")];
        let there = |id: &str| installed(&own).unwrap().iter().any(|one| one.id == id);
        let add = |folders: &[PathBuf], says: bool| {
            let asked = Cell::new(0);
            let ask = |met: Vec<Rival>| {
                asked.set(asked.get() + 1);
                assert_eq!(met[0].id, "bundled/memories");
                assert!(!there("bundled/brain"), "it could run before the answer");
                says
            };
            let meets = Meets { on: &on, ask: &ask };
            let done = install_with(&own, &[], &bundled(folders)[0], &|_| true, &meets);
            (done, asked.get())
        };
        assert_eq!(add(&brain, false), (Err(DECLINED.to_owned()), 1));
        assert!(!there("bundled/brain"));
        // Nothing is left that would be in the way.
        assert_eq!(add(&brain, true), (Ok(()), 1));
        assert!(there("bundled/brain"));
        assert_eq!(add(&plain, false), (Ok(()), 0));
    }

    #[test]
    fn a_job_is_a_plain_name() {
        let dir = tempfile::tempdir().unwrap();
        let bad = "[plugin]\nprovides = ['Memory, please']\n";
        let folder = plugin(dir.path(), "brain", bad);
        assert!(manifest::plugin(&folder).unwrap_err().contains("provides"));
    }
}
