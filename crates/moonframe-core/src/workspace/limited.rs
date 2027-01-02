//! Which modules may read the user's chats, and what the others get as
//! `app` (see [`crate::chats`]): a snapshot of their own, with counts of its
//! own, so what they may not read neither reaches them nor draws them again.
//!
//! A provider whose data says `private = true` at its top is kept whole from
//! every installed package, whatever the user allowed it: a clipboard, the
//! answers of the user's tools. A package gets `{ private = true }` for it,
//! hears nothing on its topic, and reads no text the rest draws, as that may
//! show it.
//!
//! What the app itself guards ([`crate::HostPermissions`]) is kept the same
//! way from each package the user did not allow it. So there is a snapshot
//! for each different [`Cut`] of `app`, made only while something has it.

use {
    super::{messages::topic_message, *},
    crate::{Granted, Needs, chats, host_permissions::HostPermissions, module::guard::Guard},
    std::sync::Arc,
};

/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;

/// Set by a provider at the top of its data to keep it from packages.
const PRIVATE: &str = "private";

/// What is kept from a module: the chats and all that is private, as one, and
/// the data of each provider the app guards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Cut(u64);

impl Cut {
    pub(super) const NONE: Self = Self(0);
    const PRIVATE: Self = Self(1);

    /// The guarded provider at `index`. Those past the bits there are share
    /// the last, so that one is kept rather than shown.
    fn guarded(index: usize) -> Self {
        Self(1 << (index + 1).min(63))
    }

    fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether anything that `other` lacks is lacking here.
    fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Whether all that `other` lacks is lacking here.
    pub(super) fn covers(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// What is shown for data that is kept.
fn marker() -> Data {
    Data::map([(PRIVATE, true.into())])
}

/// What is cut for the module `name`, of those in `cuts`.
pub(super) fn cut_in(cuts: &BTreeMap<String, Cut>, name: &str) -> Cut {
    cuts.get(name).copied().unwrap_or_default()
}

/// What a module's source may not read.
#[derive(Clone, Copy)]
pub(super) struct Withheld {
    chats: bool,
    private: bool,
    guarded: Cut,
}

/// `app` with something cut from it.
#[derive(Default)]
struct Snapshot {
    /// The whole `app` that `app` was made from.
    of: Option<Rc<AppData>>,
    app: Rc<AppData>,
    versions: Versions,
}

/// What a module drawn by a package may send the app's providers.
#[derive(Clone, Copy, Debug)]
pub(super) struct Standing {
    /// What the user allowed every package it is drawn by.
    granted: Granted,
    /// Whether no other package may message it, nor any mod it is drawn by
    /// up to the outermost of those: else one could have it send what only
    /// they were allowed.
    is_guarded: bool,
}

impl Standing {
    /// Of what is not known, or too deep.
    const NONE: Self = Self {
        granted: Granted::NONE,
        is_guarded: false,
    };
}

/// What modules that may not read everything see.
#[derive(Default)]
pub(super) struct Limited {
    /// Whether the app has chats, as its folders say.
    chats: bool,
    /// Mods the provider names, which get only the list.
    names: Vec<String>,
    /// The providers that said their data is private, and what is shown for
    /// it. Never taken back: an answer without the word is a slip.
    private: BTreeMap<String, SharedData>,
    /// The chats as last shared, and their list.
    list: Option<(SharedData, SharedData)>,
    /// The app's own permissions.
    host: Option<Arc<HostPermissions>>,
    snapshots: BTreeMap<Cut, Snapshot>,
    /// How many snapshots were ever made, so none counts from where one that
    /// was let go did.
    made: u64,
    /// Seen by a cut with no snapshot: nothing.
    nothing: Snapshot,
}

impl Limited {
    /// Brings the snapshot with `cut` up to `app`, the whole one.
    pub(super) fn follow(&mut self, cut: Cut, app: &Rc<AppData>, whole: &Versions) {
        if cut == Cut::NONE {
            return;
        }
        let made = &mut self.made;
        let snapshot = self.snapshots.entry(cut).or_insert_with(|| {
            *made += 1;
            Snapshot {
                // Counted from far above the whole's and each other's: a view
                // drawn from one snapshot is never taken for current against
                // the counts of another.
                versions: Versions {
                    any: *made << 40,
                    ..Versions::default()
                },
                ..Snapshot::default()
            }
        });
        if (snapshot.of.as_ref()).is_some_and(|of| Rc::ptr_eq(of, app)) {
            return;
        }
        if cut.covers(Cut::PRIVATE)
            && let Some(chat) = app.get(chats::PROVIDER)
            && !(self.list.as_ref()).is_some_and(|(of, _)| of.ptr_eq(chat))
        {
            let list = chats::list(chat);
            // An equal one keeps its backing, so nothing compares it.
            let list = match &self.list {
                Some((_, before)) if **before == list => before.clone(),
                _ => SharedData::new(list),
            };
            self.list = Some((chat.clone(), list));
        }
        let limited = Rc::new(self.cut_down(cut, app));
        let Some(snapshot) = self.snapshots.get_mut(&cut) else {
            return;
        };
        snapshot.versions.compare(&snapshot.app, &limited);
        snapshot.versions.sources.clone_from(&whole.sources);
        snapshot.app = limited;
        snapshot.of = Some(app.clone());
    }

    /// `app` without what is `cut`.
    fn cut_down(&self, cut: Cut, app: &AppData) -> AppData {
        let mut limited = app.clone();
        if cut.covers(Cut::PRIVATE) {
            if let Some(chat) = limited.get_mut(chats::PROVIDER) {
                let same = self.list.as_ref().filter(|(of, _)| of.ptr_eq(chat));
                *chat = match same {
                    Some((_, list)) => list.clone(),
                    None => SharedData::new(chats::list(chat)),
                };
            }
            for (key, shown) in &self.private {
                if let Some(value) = limited.get_mut(key) {
                    *value = shown.clone();
                }
            }
        }
        for (index, key) in self.guarded().enumerate() {
            if cut.covers(Cut::guarded(index))
                && let Some(value) = limited.get_mut(key)
            {
                *value = SharedData::new(marker());
            }
        }
        limited
    }

    /// The providers the app guards, in the order of their cuts.
    fn guarded(&self) -> impl Iterator<Item = &str> {
        let all = self
            .host
            .iter()
            .flat_map(|host| host.readable(<_>::default()));
        all.map(|(provider, _)| provider)
    }

    /// What must be cut for a module to be shown nothing of `provider`'s but
    /// that it is private: any of it.
    fn hiding(&self, provider: &str) -> Cut {
        let private = if self.private.contains_key(provider) {
            Cut::PRIVATE
        } else {
            Cut::NONE
        };
        let at = self.guarded().position(|key| key == provider);
        private.and(at.map_or(Cut::NONE, Cut::guarded))
    }

    /// What a module with this `cut` sees: its snapshot, or the whole.
    pub(super) fn seen<'a>(
        &'a self,
        cut: Cut,
        whole: (&'a Rc<AppData>, &'a Versions),
    ) -> (&'a Rc<AppData>, &'a Versions) {
        if cut == Cut::NONE {
            return whole;
        }
        let snapshot = self.snapshots.get(&cut).unwrap_or(&self.nothing);
        (&snapshot.app, &snapshot.versions)
    }
}

/// What the app guards that the user did not allow what is at `source`.
fn guarded(roots: &Roots, source: &Path) -> Cut {
    let (Some(host), Some(grants)) = (roots.host_permissions(), roots.limits(source)) else {
        return Cut::NONE;
    };
    host.readable(grants.host)
        .enumerate()
        .filter(|(_, (_, may))| !may)
        .fold(Cut::NONE, |cut, (index, _)| cut.and(Cut::guarded(index)))
}

impl Slot {
    /// What its source may not read, as `roots` say: asked once a load.
    fn withheld(&self, roots: &Roots) -> Withheld {
        *self.limited.get_or_init(|| {
            let source = self.source.as_ref();
            Withheld {
                chats: source.is_some_and(|source| !roots.reads_chats(source)),
                private: source.is_some_and(|source| !roots.reads_private(source)),
                guarded: source.map_or(Cut::NONE, |source| guarded(roots, source)),
            }
        })
    }
}

impl Workspace {
    /// Notes what the app's folders say of chats, as they are read again.
    pub(super) fn read_limits(&mut self) {
        self.limited.chats = self.roots.has_chats();
        self.limited.host = self.roots.host_permissions().cloned();
        // Another load may give each module another cut.
        self.limited
            .snapshots
            .values_mut()
            .for_each(|one| one.of = None);
        let slots = std::iter::once(&mut self.shell)
            .chain(self.mods.values_mut())
            .chain(self.demos.values_mut())
            .chain(self.instances.values_mut().map(|mounted| &mut mounted.slot));
        for slot in slots {
            slot.limited.take();
        }
    }

    /// Notes which mods get only the list, and whether it is private, before
    /// anyone hears `value`, the provider `key`'s new data.
    pub(super) fn note_limits(&mut self, key: &str, value: &Data) {
        if value.get(PRIVATE) == Some(&Data::Bool(true)) && !self.limited.private.contains_key(key)
        {
            let shown = SharedData::new(marker());
            self.limited.private.insert(key.to_owned(), shown);
            // What was made for packages before may hold it.
            self.limited
                .snapshots
                .values_mut()
                .for_each(|one| one.of = None);
        }
        if key == chats::PROVIDER {
            self.limited.names = chats::listed(value);
        }
    }

    /// Whether this app has chats, or anything private, to keep from anyone.
    fn withholds(&self) -> bool {
        self.limited.chats
            || !self.limited.private.is_empty()
            || self.host.contains_key(chats::PROVIDER)
    }

    /// All that is kept from anyone in this app.
    fn all_cuts(&self) -> Cut {
        let private = if self.withholds() {
            Cut::PRIVATE
        } else {
            Cut::NONE
        };
        let guarded = self.limited.guarded().enumerate();
        guarded.fold(private, |cut, (index, _)| cut.and(Cut::guarded(index)))
    }

    /// What the instance or mod `key`, by itself, may not read.
    fn cut_itself(&self, key: &str) -> Cut {
        let withheld = self.slot(key).map(|slot| slot.withheld(&self.roots));
        let guarded = withheld.map_or(Cut::NONE, |kept| kept.guarded);
        if !self.withholds() {
            return guarded;
        }
        let named = match self.instances.get(key).map(|mounted| &mounted.of) {
            Some(InstanceOf::Mod(name)) => Some(name.as_str()),
            Some(InstanceOf::Component(_)) => None,
            None => Some(key),
        };
        let is_limited = named.is_some_and(|name| chats::names(&self.limited.names, name))
            || withheld.is_some_and(|kept| {
                kept.chats || (kept.private && !self.limited.private.is_empty())
            });
        if is_limited {
            guarded.and(Cut::PRIVATE)
        } else {
            guarded
        }
    }

    /// What is kept from the module `key`: from a package the user did not
    /// allow it, or a mod the `chat` provider names, and from whatever either
    /// drew, however deep, and any component of theirs.
    pub(super) fn cut_of(&self, key: &str) -> Cut {
        let all = self.all_cuts();
        let mut cut = Cut::NONE;
        let mut at = key;
        for _ in 0..MAX_OWNERS {
            // Nothing more to keep from it.
            if cut == all {
                return cut;
            }
            cut = cut.and(self.cut_itself(at));
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return cut,
            }
        }
        all
    }

    /// The mods and previews something is kept from, by name.
    pub(super) fn limited_mods(&self) -> BTreeMap<String, Cut> {
        if self.all_cuts() == Cut::NONE {
            return BTreeMap::new();
        }
        self.mods
            .keys()
            .chain(self.demos.keys())
            .map(|name| (name, self.cut_itself(name)))
            .filter(|(_, cut)| *cut != Cut::NONE)
            .map(|(name, cut)| (name.clone(), cut))
            .collect()
    }

    /// Lets go of the snapshots no module has the cut of any more, as grants
    /// change and modules go, once `limited` holds those just drawn.
    pub(super) fn release_snapshots(&mut self, limited: &BTreeMap<String, Cut>) {
        let unused: Vec<Cut> = (self.limited.snapshots.keys().copied())
            .filter(|cut| !limited.values().any(|used| used == cut))
            // One asleep keeps its own, so it wakes without drawing again.
            .filter(|cut| !self.instances.keys().any(|key| self.cut_of(key) == *cut))
            .collect();
        if unused.is_empty() {
            return;
        }
        let limited = &mut self.limited;
        limited.snapshots.retain(|cut, _| !unused.contains(cut));
        // The chats' list is made for these alone.
        if !(limited.snapshots.keys()).any(|cut| cut.covers(Cut::PRIVATE)) {
            limited.list = None;
        }
    }

    /// How many snapshots are held.
    #[cfg(test)]
    pub(crate) fn snapshots_held(&self) -> usize {
        self.limited.snapshots.len()
    }

    /// What is kept from the instance at `key`, `limited` being the modules
    /// found to so far, whoever drew it among them; it joins them.
    pub(super) fn limit_instance(
        &self,
        key: &str,
        owner: &str,
        limited: &mut BTreeMap<String, Cut>,
    ) -> Cut {
        let cut = cut_in(limited, owner).and(self.cut_itself(key));
        if cut != Cut::NONE {
            limited.insert(key.to_owned(), cut);
        }
        cut
    }

    /// Whether the module `from` may send `message` to `provider`, as far as
    /// the app guards it: the user must allow every package it is drawn by,
    /// so none borrows another's leave. `clicked` tells whether their click
    /// in it brought this about.
    pub(super) fn may_send(
        &self,
        from: &str,
        provider: &str,
        message: &Data,
        clicked: impl FnOnce() -> bool,
    ) -> Result<(), Error> {
        let Some(host) = self.roots.host_permissions() else {
            return Ok(());
        };
        let needs = host.needs(provider, message);
        if needs == Needs::Nothing {
            return Ok(());
        }
        let Some(standing) = self.standing(from) else {
            return Ok(());
        };
        let refused = |why: String| Err(Error::new(format!("`{PROVIDER}{provider}`: {why}")));
        let (name, by_click) = match needs {
            Needs::Nothing => return Ok(()),
            Needs::Permission(name) => (name, false),
            Needs::Click(name) => (name, true),
            Needs::Never => return refused("the app takes this from no package".to_owned()),
        };
        let needed = host.granted(name);
        if needed == Granted::NONE || !standing.granted.covers(needed) {
            return refused(format!(
                "the user did not allow it: list `{name}` in the package's moonframe.toml, \
                 which asks them as it is installed"
            ));
        }
        if !standing.is_guarded {
            return refused(
                "another plugin could have this mod send it: set `guarded = true` on the mod, or \
                 `guarded = \"package\"` to hear those that came with it"
                    .to_owned(),
            );
        }
        if by_click && self.has_agent_view(from) {
            return refused(
                "agents may use this mod's view (`agents`), so a click there may not be the user's"
                    .to_owned(),
            );
        }
        if by_click && !clicked() {
            return refused("it takes the user's own click in this mod".to_owned());
        }
        Ok(())
    }

    /// What the module `key` may send, with every package it is drawn by:
    /// nothing limits the app's own, which are not asked. One that left has
    /// what it had until its last words are heard; any other that is gone,
    /// or too deep, has nothing.
    pub(super) fn standing(&self, key: &str) -> Option<Standing> {
        let mut standing: Option<Standing> = None;
        // A mod drawn in another hears for itself (`hears_from`), so each
        // must be guarded; a component is reached through its mod, or
        // through the outermost of the package's around it.
        let mut mods_guarded = true;
        let mut package_guarded = None;
        let mut at = key;
        for _ in 0..MAX_OWNERS {
            let Some(slot) = self.slot(at) else {
                let departed = self.departed.get(key).copied();
                return departed.unwrap_or(Some(Standing::NONE));
            };
            let module = slot.module.as_ref();
            let guarded = module.is_some_and(|module| module.guarded() != Guard::Open);
            if let Some(limits) = slot.source().and_then(|source| self.roots.limits(source)) {
                let before = standing.map_or(limits.host, |inner| inner.granted);
                package_guarded = Some(guarded);
                standing = Some(Standing {
                    granted: limits.host.common(before),
                    is_guarded: mods_guarded && guarded,
                });
            }
            if !at.contains('/') {
                mods_guarded &= package_guarded.take().unwrap_or(guarded);
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return standing,
            }
        }
        Some(Standing::NONE)
    }

    /// Whether the module `key` may send the app's providers what a package
    /// with only `granted` may not: a click there would lend it that.
    fn sends_more(&self, key: &str, granted: Granted) -> bool {
        self.roots.host_permissions().is_some()
            && self
                .standing(key)
                .is_none_or(|theirs| !granted.covers(theirs.granted))
    }

    /// The modules a provider in `folder` may neither read nor act on with
    /// `moonframe.view`: for an installed package's, in an app with any, all
    /// but its own and those that get no more than any package. The rest may show a
    /// chat, and a click there sends to it or answers what its agent asks,
    /// which is the user's to do whatever they allowed the package. Another
    /// package's guarded activity can show private data even without chats.
    pub fn kept_from_provider(&self, folder: &Path) -> BTreeSet<String> {
        let Some(plugin) = self.roots.plugin(folder) else {
            return BTreeSet::new();
        };
        let own = |key: &str| {
            let mut at = key;
            for _ in 0..MAX_OWNERS {
                let source = self.slot(at).and_then(Slot::source);
                if source.and_then(|source| self.roots.plugin(source)) == Some(plugin) {
                    return true;
                }
                match self.instances.get(at) {
                    Some(mounted) => at = &mounted.owner,
                    None => return false,
                }
            }
            false
        };
        let all = self.all_cuts();
        std::iter::once(SHELL)
            .chain(self.mods.keys().map(String::as_str))
            .chain(self.instances.keys().map(String::as_str))
            .filter(|key| {
                if let Some(source) = self.guarded_source(key) {
                    return self.roots.package_of(source) != Some(plugin.folder);
                }
                let reads_more = all != Cut::NONE && self.cut_of(key) != all;
                (reads_more || self.sends_more(key, plugin.grants.host)) && !own(key)
            })
            .map(str::to_owned)
            .collect()
    }

    /// `app` as the module `key` sees it, and the counts its view was drawn
    /// against.
    pub(super) fn seen_by(&self, key: &str) -> (Rc<AppData>, &Versions) {
        let cut = self.cut_of(key);
        let (seen, versions) = self.limited.seen(cut, (&self.app, &self.versions));
        let snapshot = self.limited.snapshots.get(&cut);
        let is_current = snapshot
            .and_then(|snapshot| snapshot.of.as_ref())
            .is_some_and(|of| Rc::ptr_eq(of, &self.app));
        if cut == Cut::NONE || is_current {
            return (seen.clone(), versions);
        }
        // Not drawn since: made for this once.
        (Rc::new(self.limited.cut_down(cut, &self.app)), versions)
    }

    /// Whether `key` is shown only that `provider`'s data is private.
    fn is_hidden(&self, provider: &str, key: &str) -> bool {
        let hiding = self.limited.hiding(provider);
        hiding != Cut::NONE && self.cut_of(key).meets(hiding)
    }

    fn is_chat_list(&self, provider: &str, key: &str) -> bool {
        provider == chats::PROVIDER && self.cut_of(key).covers(Cut::PRIVATE)
    }

    /// The host's `name` as the module `key` may see it.
    pub(super) fn host_seen_by(&self, key: &str, name: &str) -> Option<Data> {
        let value = self.host_value(name)?;
        if self.is_hidden(name, key) {
            return Some(marker());
        }
        if self.is_chat_list(name, key) {
            return Some(chats::list(value));
        }
        Some(value.clone())
    }

    /// `value`, published on the topic `name`, for the module `key` if it
    /// hears it: the list, where that is all it gets of it.
    pub(super) fn delivery(
        &self,
        name: &str,
        value: &Data,
        (key, module): (&str, &Module),
        list: &std::cell::OnceCell<Data>,
    ) -> Option<(String, String, Data)> {
        let provider = name.strip_prefix(PROVIDER_TOPIC);
        if provider.is_some_and(|provider| self.is_hidden(provider, key)) {
            return None;
        }
        let value = if provider.is_some_and(|provider| self.is_chat_list(provider, key)) {
            list.get_or_init(|| chats::list(value))
        } else {
            value
        };
        module.accepts_topic(name, value).then(|| {
            (
                format!("{TOPIC}{name}"),
                key.to_owned(),
                topic_message(name, value),
            )
        })
    }
}
