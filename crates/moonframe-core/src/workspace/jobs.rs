//! Who asks `provider:jobs` for scheduled runs. A job acts with the user's
//! leave and no review of its own, so the provider is told who asks by the
//! app, which knows, and never takes a message's word for it: each arrives as
//! `{ by = { plugin, mod }, msg }`, or `{ app = true, msg }` from the app's
//! own mods, those of a plugin it ships included. Checked at every message, against what the user allows now. The
//! `plugin` is its package, as another plugin may have its name.
//!
//! A run comes back as `{ plugin, msg }`, and is told only to a mod that is
//! still that plugin's.

use super::*;

/// The provider whose messages these are.
const JOBS: &str = "jobs";
/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;
const ONLY_PLUGINS: &str = "only an installed plugin has jobs, asked for by its own mods";
const NOT_ALLOWED: &str = "the user did not allow it: list `jobs` in the package's moonframe.toml, \
                           which asks them as it is installed";
/// What a plugin asks of its own jobs, which the app's mods have none of.
const ACTIONS: &[&str] = &["schedule", "cancel", "done", "failed"];

/// The mod `from` is, is a copy of, or is drawn by.
fn module(from: &str) -> &str {
    from.split(['/', '#']).next().unwrap_or(from)
}

impl Workspace {
    /// `msg` from the module `from` as `provider` gets it, or the answer that
    /// refuses it. Every provider but this one and the events gets it as it is.
    pub(super) fn checked(&self, provider: &str, from: &str, msg: Data) -> Result<Data, Data> {
        if provider == publishers::EVENTS {
            return self.publisher_checked(from, msg);
        }
        if provider != JOBS {
            return Ok(msg);
        }
        let action = ACTIONS.iter().find(|key| msg.get(key).is_some());
        let sender = match self.job_sender(from) {
            // One the app ships or requires was never asked about.
            Ok(None) if action.is_some() && self.in_package(from) => Err(NOT_ALLOWED.to_owned()),
            sender => sender,
        };
        match sender {
            Ok(Some(plugin)) => {
                let by = Data::map([("plugin", plugin.into()), ("mod", module(from).into())]);
                Ok(Data::map([("by", by), ("msg", msg)]))
            },
            Ok(None) => Ok(Data::map([("app", Data::Bool(true)), ("msg", msg)])),
            Err(problem) => {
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

    /// Whether the mod `from` is of came in a package.
    fn in_package(&self, from: &str) -> bool {
        let source = self.slot(module(from)).and_then(Slot::source);
        source.is_some_and(|source| self.roots.package_of(source).is_some())
    }

    /// What a provider tells `to`, and who hears it: all but this one's and
    /// the events' as it is.
    pub(super) fn told_by_provider<'a>(
        &mut self,
        from: &str,
        to: &'a str,
        msg: Data,
    ) -> Option<(&'a str, Data)> {
        if from.strip_prefix(PROVIDER) == Some(publishers::EVENTS) {
            return Some((to, self.told_of_event(to, msg)?));
        }
        self.told_of_job(from, to, msg)
    }

    /// What the provider tells `to`, and who hears it. A run is for a plugin: a
    /// mod that took the place of its mod, or shows it, is told nothing. One
    /// asked for by a copy that is no longer drawn goes to the mod itself.
    fn told_of_job<'a>(&self, from: &str, to: &'a str, msg: Data) -> Option<(&'a str, Data)> {
        if from.strip_prefix(PROVIDER) != Some(JOBS) {
            return Some((to, msg));
        }
        let Some(plugin) = msg.get("plugin").and_then(Data::as_str) else {
            return Some((to, msg));
        };
        let own = |to: &&str| matches!(self.job_sender(to), Ok(Some(is)) if is == plugin);
        let to = [to, module(to)].into_iter().find(own);
        let Some(to) = to else {
            tracing::warn!("a job of {plugin} has no mod of that plugin to go to");
            return None;
        };
        Some((to, msg.get("msg").cloned().unwrap_or_default()))
    }

    /// Whether `from` is the app's own, as is all it is drawn by.
    pub(super) fn is_the_apps_own(&self, from: &str) -> bool {
        matches!(self.job_sender(from), Ok(None))
    }

    /// The package of the plugin `from` is of, or none for the app's own. All it
    /// is drawn by has to be the app's or that plugin's: a window an agent
    /// wrote may show a plugin's mod, or a component of the app's, and
    /// borrows the leave of neither.
    fn job_sender(&self, from: &str) -> Result<Option<String>, String> {
        let mut asker = None;
        let mut at = from;
        for _ in 0..MAX_OWNERS {
            let source = self.slot(at).and_then(Slot::source).ok_or(ONLY_PLUGINS)?;
            let plugin = self.roots.job_plugin(source);
            if plugin.is_none() && !self.roots.is_the_apps(source) {
                return Err(ONLY_PLUGINS.to_owned());
            }
            // What runs in a module asks as it. One of the app's that only
            // draws the asker says nothing for it: the user may have changed a
            // component there, and still sees their jobs.
            let came_with = |file: &Path| plugin.is_some() && self.roots.job_plugin(file) == plugin;
            if (plugin.is_some() || at == from) && !self.runs_only(at, came_with) {
                return Err(ONLY_PLUGINS.to_owned());
            }
            if plugin.is_some_and(|plugin| !plugin.grants.jobs) {
                return Err(NOT_ALLOWED.to_owned());
            }
            let first = *asker.get_or_insert(plugin);
            if plugin.is_some() && plugin != first {
                return Err(ONLY_PLUGINS.to_owned());
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return Ok(first.map(|plugin| self.roots.package_id(plugin.folder))),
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
