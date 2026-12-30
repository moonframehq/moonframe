//! Who sends `provider:events` something. A stream belongs to a mod, and an
//! approval to the package that mod is of, so the app says which one it is and
//! never takes a message's word for it: each arrives as
//! `{ by = { mod, package? }, msg }`. A mod of the app's or the user's own has
//! no package.
//!
//! What a mod draws publishes for it, but only its own components and the
//! app's do: where two packages bring one name, a mod may be drawn with the
//! other's.
//!
//! An event comes back as `{ package, msg }`, and is told only to a mod that is
//! still that package's. Else the provider hears `{ gone = <mod>, package }`,
//! and keeps it for when that package's is back.

use super::*;

/// The provider whose messages these are.
pub(super) const EVENTS: &str = "events";
/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;
const BORROWED: &str = "a component of another package draws here: only the mod's own, and the \
                        app's, publish its events";

impl Workspace {
    /// `msg` from the module `from` as the events get it, or the answer that
    /// refuses it.
    pub(super) fn publisher_checked(&self, from: &str, msg: Data) -> Result<Data, Data> {
        if msg.get("publish").is_some()
            && let Err(problem) = self.speaks_for_its_mod(from)
        {
            let mut answer = BTreeMap::from([
                ("events".to_owned(), "publish".into()),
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
        let (Some(package), Some(told)) = (msg.get("package"), msg.get("msg")) else {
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
