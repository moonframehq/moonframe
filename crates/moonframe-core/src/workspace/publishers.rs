//! Who sends `provider:events` something. A stream belongs to a mod, and an
//! approval to the package that mod is of, so the app says which one it is and
//! never takes a message's word for it: each arrives as
//! `{ by = { mod, package? }, msg }`. A mod of the app's or the user's own has
//! no package. What a page of the app's own asks also has `app = true`: only
//! those may see the events of every stream (`show`).
//!
//! What a mod draws publishes for it, but only its own components and the
//! app's do: where two packages bring one name, a mod may be drawn with the
//! other's.
//!
//! An event comes back as `{ package, msg }`, and is told only to a mod that is
//! still that package's. Else the provider hears `{ gone = <mod>, package }`,
//! and keeps it for when that package's is back. What a page of the app's own is
//! shown comes as `{ app = true, msg }`, and is told only to one that still is:
//! else the provider hears `{ gone = <page>, app = true }`.

use super::*;

/// The provider whose messages these are.
pub(super) const EVENTS: &str = "events";
/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;
const NOT_THE_APPS: &str =
    "only a page of the app's own shows every event; follow a stream instead";
const BORROWED: &str = "a component of another package draws here: only the mod's own, and the \
                        app's, publish its events";

impl Workspace {
    /// `msg` from the module `from` as the events get it, or the answer that
    /// refuses it.
    pub(super) fn publisher_checked(&self, from: &str, msg: Data) -> Result<Data, Data> {
        // Anyone may stop: a page says so as it goes, when nothing is known of
        // it anymore.
        let shows = msg
            .get("show")
            .is_some_and(|show| *show != Data::Bool(false));
        let app = shows && self.is_the_apps_own(from);
        let refused = if msg.get("publish").is_some() {
            (self.speaks_for_its_mod(from).err()).map(|problem| ("publish", problem))
        } else {
            (shows && !app).then_some(("show", NOT_THE_APPS))
        };
        if let Some((action, problem)) = refused {
            let mut answer = BTreeMap::from([
                ("events".to_owned(), action.into()),
                ("ok".to_owned(), false.into()),
                ("error".to_owned(), problem.into()),
            ]);
            if let Some(id) = msg.get("id") {
                answer.insert("id".to_owned(), id.clone());
            }
            return Err(Data::Map(answer));
        }
        let top = top(from);
        let mut by = BTreeMap::from([("mod".to_owned(), Data::from(top))]);
        if let Some(package) = self.package_it_came_with(top) {
            by.insert("package".to_owned(), package.into());
        }
        if app {
            by.insert("app".to_owned(), true.into());
        }
        Ok(Data::map([("by", Data::Map(by)), ("msg", msg)]))
    }

    /// The package the mod `top` was loaded from; none for one of the app's or
    /// the user's own.
    fn package_it_came_with(&self, top: &str) -> Option<String> {
        self.roots.plugin_of(self.slot(top)?.source()?)
    }

    /// What of `msg`, from the events, `to` is told: nothing of an event for
    /// the mod of another package that had its name.
    pub(super) fn told_of_event(&mut self, to: &str, msg: Data) -> Option<Data> {
        let told = msg.get("msg");
        if let Some(told) = told.filter(|_| msg.get("app") == Some(&true.into())) {
            if self.is_the_apps_own(to) {
                return Some(told.clone());
            }
            let gone = Data::map([("gone", to.into()), ("app", true.into())]);
            self.outbox.push((EVENTS.to_owned(), String::new(), gone));
            return None;
        }
        let (Some(package), Some(told)) = (msg.get("package"), told) else {
            return Some(msg);
        };
        let is = self.package_it_came_with(top(to)).unwrap_or_default();
        // With no mod there the app says so itself.
        if self.slot(to).is_none() || package.as_str() == Some(&is) {
            return Some(told.clone());
        }
        let gone = Data::map([("gone", to.into()), ("package", package.clone())]);
        self.outbox.push((EVENTS.to_owned(), String::new(), gone));
        None
    }

    /// Whether `from`, and all that draws it up to its mod, came with that mod
    /// or with the app.
    fn speaks_for_its_mod(&self, from: &str) -> Result<(), &'static str> {
        let top = top(from);
        let own = self.slot(top).and_then(Slot::source);
        let mut at = from;
        let came_with = |source: &Path| own.is_some_and(|own| self.roots.together(own, source));
        for _ in 0..MAX_OWNERS {
            if !self.runs_only(at, came_with) {
                return Err(BORROWED);
            }
            if at == top {
                return Ok(());
            }
            let source = self.slot(at).and_then(Slot::source).ok_or(BORROWED)?;
            if !self.roots.is_the_apps(source) && !came_with(source) {
                return Err(BORROWED);
            }
            at = &self.instances.get(at).ok_or(BORROWED)?.owner;
        }
        Err("it is drawn too deep")
    }

    /// Whether each component that ran in the module `at` is the app's or one
    /// that `came_with` it, by the file it was read from then. One without a state of its own is a part of the module
    /// that uses it, and what it sends is that module's. One with a state is
    /// loaded there too.
    pub(super) fn runs_only(&self, at: &str, came_with: impl Fn(&Path) -> bool) -> bool {
        let module = self.slot(at).and_then(|slot| slot.module.as_ref());
        module.is_some_and(|module| {
            module.ran_only(|file| self.roots.is_the_apps(file) || came_with(file))
        })
    }
}

/// The mod, or the copy of one, that `from` is or is drawn by.
fn top(from: &str) -> &str {
    from.split('/').next().unwrap_or(from)
}
