//! Who asks `provider:jobs` for scheduled runs. A job acts with the user's
//! leave and no review of its own, so the provider is told who asks by the
//! app, which knows, and never takes a message's word for it: each arrives as
//! `{ by = { plugin, mod }, msg }`, or `{ app = true, msg }` from the app's
//! own mods. Checked at every message, against what the user allows now.

use super::*;

/// The provider whose messages these are.
const JOBS: &str = "jobs";
/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;
const ONLY_PLUGINS: &str = "only an installed plugin has jobs, asked for by its own mods";

impl Workspace {
    /// `msg` from the module `from` as `provider` gets it, or the answer that
    /// refuses it. Every provider but this one gets it as it is.
    pub(super) fn checked(&self, provider: &str, from: &str, msg: Data) -> Result<Data, Data> {
        if provider != JOBS {
            return Ok(msg);
        }
        match self.job_sender(from) {
            Ok(Some(plugin)) => {
                let name = from.split(['/', '#']).next().unwrap_or(from);
                let by = Data::map([("plugin", plugin.into()), ("mod", name.into())]);
                Ok(Data::map([("by", by), ("msg", msg)]))
            },
            Ok(None) => Ok(Data::map([("app", Data::Bool(true)), ("msg", msg)])),
            Err(problem) => {
                const ACTIONS: &[&str] = &["schedule", "cancel", "done", "failed"];
                let action = ACTIONS.iter().find(|key| msg.get(key).is_some());
                let mut answer = BTreeMap::from([
                    ("jobs".to_owned(), (*action.unwrap_or(&"refused")).into()),
                    ("ok".to_owned(), Data::Bool(false)),
                    ("error".to_owned(), problem.into()),
                ]);
                if let Some(id) = msg.get("id") {
                    answer.insert("id".to_owned(), id.clone());
                }
                Err(Data::Map(answer))
            },
        }
    }

    /// The name of the plugin `from` is of, or none for the app's own. All it
    /// is drawn by has to be the app's or that plugin's: a window an agent
    /// wrote may show a plugin's mod, or a component of the app's, and
    /// borrows the leave of neither.
    fn job_sender(&self, from: &str) -> Result<Option<&str>, String> {
        let mut asker = None;
        let mut at = from;
        for _ in 0..MAX_OWNERS {
            let source = self.slot(at).and_then(Slot::source).ok_or(ONLY_PLUGINS)?;
            let plugin = self.roots.job_plugin(source);
            if plugin.is_none() && !self.roots.is_the_apps(source) {
                return Err(ONLY_PLUGINS.to_owned());
            }
            if plugin.is_some_and(|plugin| !plugin.grants.jobs) {
                return Err(
                    "the user did not allow it: list `jobs` in the package's moonframe.toml, \
                     which asks them as it is installed"
                        .to_owned(),
                );
            }
            let first = *asker.get_or_insert(plugin);
            if plugin.is_some() && plugin != first {
                return Err(ONLY_PLUGINS.to_owned());
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return Ok(first.map(|plugin| plugin.name)),
            }
        }
        Err("it is drawn too deep".to_owned())
    }

    /// Tells the provider which plugins may have jobs now, as the app loads.
    /// With none, nothing: being told would start it.
    pub(super) fn tell_jobs(&mut self) {
        if self.roots.job_plugins().next().is_some() {
            self.send_roster();
        }
    }

    /// Lays the app over from `roots`. When the last plugin with jobs goes,
    /// they stop here: [`Self::tell_jobs`] tells of none.
    pub(super) fn change_roots(&mut self, roots: Roots) {
        let had = self.roots.job_plugins().next().is_some();
        self.roots = roots;
        if had && self.roots.job_plugins().next().is_none() {
            self.send_roster();
        }
    }

    fn send_roster(&mut self) {
        if !self.roots.has_provider(JOBS) {
            return;
        }
        let names = self.roots.job_plugins().map(Data::from).collect();
        let told = Data::map([("plugins", Data::List(names))]);
        self.outbox.push((JOBS.to_owned(), String::new(), told));
    }
}
