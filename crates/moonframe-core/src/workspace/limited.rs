//! Which modules may read the user's chats, and what the others get as
//! `app` (see [`crate::chats`]): a snapshot of their own, with counts of its
//! own, so what they may not read neither reaches them nor draws them again.
//!
//! A provider whose data says `private = true` at its top is kept whole from
//! every installed package, whatever the user allowed it: a clipboard, the
//! answers of the user's tools. A package gets `{ private = true }` for it,
//! hears nothing on its topic, and reads no text the rest draws, as that may
//! show it.

use {
    super::{messages::topic_message, *},
    crate::chats,
};

/// How far up an instance's owners is looked.
const MAX_OWNERS: usize = 64;

/// Set by a provider at the top of its data to keep it from packages.
const PRIVATE: &str = "private";

/// What a module's source may not read.
#[derive(Clone, Copy)]
pub(super) struct Withheld {
    chats: bool,
    private: bool,
}

/// What modules without leave to read chats, or what is private, see.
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
    /// The whole `app` that `app` was made from.
    of: Option<Rc<AppData>>,
    app: Rc<AppData>,
    versions: Versions,
}

impl Default for Limited {
    fn default() -> Self {
        Self {
            chats: false,
            names: Vec::new(),
            private: BTreeMap::new(),
            list: None,
            of: None,
            app: Rc::default(),
            // Counted from the upper half: a view drawn from one snapshot is
            // never taken for current against the counts of the other.
            versions: Versions {
                any: u64::MAX / 2,
                ..Versions::default()
            },
        }
    }
}

impl Limited {
    /// Brings its snapshot up to `app`, the whole one.
    pub(super) fn follow(&mut self, app: &Rc<AppData>, whole: &Versions) {
        if self.of.as_ref().is_some_and(|of| Rc::ptr_eq(of, app)) {
            return;
        }
        let mut limited = (**app).clone();
        if let Some(chat) = limited.get_mut(chats::PROVIDER) {
            let same = self.list.as_ref().filter(|(of, _)| of.ptr_eq(chat));
            let list = match same {
                Some((_, list)) => list.clone(),
                None => {
                    let list = chats::list(chat);
                    // An equal one keeps its backing, so nothing compares it.
                    match &self.list {
                        Some((_, before)) if **before == list => before.clone(),
                        _ => SharedData::new(list),
                    }
                },
            };
            self.list = Some((chat.clone(), list.clone()));
            *chat = list;
        }
        for (key, shown) in &self.private {
            if let Some(value) = limited.get_mut(key) {
                *value = shown.clone();
            }
        }
        let limited = Rc::new(limited);
        self.versions.compare(&self.app, &limited);
        self.versions.sources.clone_from(&whole.sources);
        self.app = limited;
        self.of = Some(app.clone());
    }

    /// What a module sees: this if it is `limited`, else the whole.
    pub(super) fn seen<'a>(
        &'a self,
        limited: bool,
        whole: (&'a Rc<AppData>, &'a Versions),
    ) -> (&'a Rc<AppData>, &'a Versions) {
        if limited {
            (&self.app, &self.versions)
        } else {
            whole
        }
    }
}

impl Slot {
    /// What its source may not read, as `roots` say: asked once a load.
    fn withheld(&self, roots: &Roots) -> Withheld {
        *self.limited.get_or_init(|| {
            let source = self.source.as_ref();
            Withheld {
                chats: source.is_some_and(|source| !roots.reads_chats(source)),
                private: source.is_some_and(|source| !roots.reads_private(source)),
            }
        })
    }
}

impl Workspace {
    /// Notes what the app's folders say of chats, as they are read again.
    pub(super) fn read_limits(&mut self) {
        self.limited.chats = self.roots.has_chats();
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
        if value.get(PRIVATE) == Some(&Data::Bool(true)) && !self.is_private(key) {
            let shown = SharedData::new(Data::map([(PRIVATE, true.into())]));
            self.limited.private.insert(key.to_owned(), shown);
            // What was made for packages before may hold it.
            self.limited.of = None;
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

    fn is_private(&self, provider: &str) -> bool {
        self.limited.private.contains_key(provider)
    }

    /// Whether the instance or mod `key`, by itself, may not read chats, or
    /// what is private where anything is.
    pub(super) fn limited_itself(&self, key: &str) -> bool {
        let named = match self.instances.get(key).map(|mounted| &mounted.of) {
            Some(InstanceOf::Mod(name)) => Some(name.as_str()),
            Some(InstanceOf::Component(_)) => None,
            None => Some(key),
        };
        named.is_some_and(|name| chats::names(&self.limited.names, name))
            || self
                .slot(key)
                .map(|slot| slot.withheld(&self.roots))
                .is_some_and(|kept| {
                    kept.chats || (kept.private && !self.limited.private.is_empty())
                })
    }

    /// Whether the module `key` gets the list of chats, not what is in
    /// them: a package the user did not allow, a mod the provider names, or
    /// whatever either drew, however deep, and any component of theirs.
    pub(super) fn list_only(&self, key: &str) -> bool {
        if !self.withholds() {
            return false;
        }
        let mut at = key;
        for _ in 0..MAX_OWNERS {
            if self.limited_itself(at) {
                return true;
            }
            match self.instances.get(at) {
                Some(mounted) => at = &mounted.owner,
                None => return false,
            }
        }
        true
    }

    /// The mods and previews that get only the list, by name.
    pub(super) fn limited_mods(&self) -> BTreeSet<String> {
        if !self.withholds() {
            return BTreeSet::new();
        }
        self.mods
            .keys()
            .chain(self.demos.keys())
            .filter(|name| self.limited_itself(name))
            .cloned()
            .collect()
    }

    /// Whether the instance at `key` gets only the list, `limited` being the
    /// modules found to so far, whoever drew it among them; it joins them.
    pub(super) fn limit_instance(
        &self,
        key: &str,
        owner: &str,
        limited: &mut BTreeSet<String>,
    ) -> bool {
        let is = self.withholds() && (limited.contains(owner) || self.limited_itself(key));
        if is {
            limited.insert(key.to_owned());
        }
        is
    }

    /// The modules a provider in `folder` may neither read nor act on with
    /// `moonframe.view`: for an installed package's, in an app with any, all
    /// but its own and those that get only the list. The rest may show a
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
        std::iter::once(SHELL)
            .chain(self.mods.keys().map(String::as_str))
            .chain(self.instances.keys().map(String::as_str))
            .filter(|key| {
                if let Some(source) = self.guarded_source(key) {
                    return self.roots.package_of(source) != Some(plugin.folder);
                }
                self.withholds() && !own(key) && !self.list_only(key)
            })
            .map(str::to_owned)
            .collect()
    }

    /// `app` as the module `key` sees it, and the counts its view was drawn
    /// against.
    pub(super) fn seen_by(&self, key: &str) -> (Rc<AppData>, &Versions) {
        if !self.list_only(key) {
            return (self.app.clone(), &self.versions);
        }
        if (self.limited.of.as_ref()).is_some_and(|of| Rc::ptr_eq(of, &self.app)) {
            return (self.limited.app.clone(), &self.limited.versions);
        }
        // Not drawn since: made for this once.
        let mut app = (*self.app).clone();
        if let Some(chat) = app.get_mut(chats::PROVIDER) {
            *chat = SharedData::new(chats::list(chat));
        }
        for (key, shown) in &self.limited.private {
            if let Some(value) = app.get_mut(key) {
                *value = shown.clone();
            }
        }
        (Rc::new(app), &self.limited.versions)
    }

    /// The host's `name` as the module `key` may see it.
    pub(super) fn host_seen_by(&self, key: &str, name: &str) -> Option<Data> {
        let value = self.host_value(name)?;
        let shown = self.limited.private.get(name);
        if (shown.is_none() && name != chats::PROVIDER) || !self.list_only(key) {
            return Some(value.clone());
        }
        Some(shown.map_or_else(|| chats::list(value), |shown| (**shown).clone()))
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
        if provider.is_some_and(|name| self.is_private(name)) && self.list_only(key) {
            return None;
        }
        let withheld = provider == Some(chats::PROVIDER) && self.list_only(key);
        let value = if withheld {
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
