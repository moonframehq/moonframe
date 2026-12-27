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
    super::{super::manifest, bundled::title_case, installed_with},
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
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let others = (plugins.iter())
        .filter(|one| one.id != id && one.enabled && !one.needed && one.problem.is_none());
    Ok(others
        .filter_map(|one| {
            let meta = manifest::plugin(&one.folder).ok()??;
            let job = jobs.iter().find(|job| meta.provides.contains(job))?;
            Some(Rival {
                id: one.id.clone(),
                title: (meta.title.filter(|text| super::fits(text, super::TITLE)))
                    .unwrap_or_else(|| title_case(&one.name)),
                job: job.clone(),
            })
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{
            super::{bundled, install, set_enabled_with},
            *,
        },
        std::fs,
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
    fn a_job_is_a_plain_name() {
        let dir = tempfile::tempdir().unwrap();
        let bad = "[plugin]\nprovides = ['Memory, please']\n";
        let folder = plugin(dir.path(), "brain", bad);
        assert!(manifest::plugin(&folder).unwrap_err().contains("provides"));
    }
}
