//! A miniapp entry's own components and stylesheet: its `use` finds
//! `<entry>/components/<name>.luau` before the app's, and the `rules` of its
//! `<entry>/style.luau` apply only to what it draws, under its own `styles`.
//! A mod of an installed package has a scope too where another package brings a
//! component of the same name: its `use` finds its own package's.

use {
    super::*,
    crate::{
        disk,
        read::{Cx, Read as _},
        vm::{self, Meter},
    },
    mlua::Value,
};

/// How far up an instance's owners a scope is looked for.
const MAX_OWNERS: usize = 32;

/// What one entry, or an installed package, brings beside its mod.
pub(super) struct Scope {
    /// For a mod of an installed package. Its components are for that mod
    /// alone: in another one it mounts they would run as that one.
    package: bool,
    library: Library,
    rules: Rules,
    /// Why its stylesheet did not load; the last good rules stay.
    style_error: Option<Error>,
    /// What its stylesheet's problem is told under: `<entry>/style.luau`.
    style_name: String,
}

impl Workspace {
    /// Reads every entry's components and stylesheet again, over the app's
    /// library and stylesheet, which must be loaded first; and the components
    /// of `packaged`, by mod ([`Roots::packaged_components`]).
    pub(super) fn load_scopes(&mut self, packaged: BTreeMap<String, BTreeMap<String, PathBuf>>) {
        let mut scopes = BTreeMap::new();
        for (name, files) in packaged {
            let names: Vec<String> = files.keys().cloned().collect();
            let library = self.library.with(files).with_features(&self.capabilities);
            let own = names.iter().filter(|name| library.file(name).is_some());
            // The app has the styles of the components used everywhere alone.
            let rules = library.rules_of(own, &self.stylesheet);
            scopes.insert(name, Scope {
                package: true,
                library,
                rules,
                style_error: None,
                style_name: String::new(),
            });
        }
        for (name, entry) in self.roots.external_entries() {
            let previous = self.scopes.remove(name);
            let (rules, style_error) = match read_style(&entry.style_file(), &self.stylesheet) {
                Ok(rules) => (rules, None),
                Err(error) => (
                    previous.map(|scope| scope.rules).unwrap_or_default(),
                    Some(error),
                ),
            };
            scopes.insert(name.clone(), Scope {
                package: false,
                library: self.library.with(entry.components()),
                rules,
                style_error,
                style_name: format!("{name}/style.luau"),
            });
        }
        self.scopes = scopes;
    }

    /// Each entry's stylesheet that did not load, under its file's name, so
    /// a headless check fails on it as on the app's own.
    pub(super) fn scope_problems(&self) -> impl Iterator<Item = (&str, &Error)> {
        self.scopes.values().filter_map(|scope| {
            scope
                .style_error
                .as_ref()
                .map(|error| (scope.style_name.as_str(), error))
        })
    }

    /// What the mods and instances in `owners` (those a view read reached)
    /// report wrong, and the stylesheet (`<entry>/style.luau`) of each entry
    /// those owners belong to — itself, a mounted copy (`<entry>#id`), or a
    /// component inside it. Demos, component previews, app-wide stylesheet
    /// and locale errors, host problems, and unreached instances never enter.
    pub fn view_problems(&self, owners: &BTreeSet<String>) -> Vec<(&str, &Error)> {
        let reached_scopes: BTreeSet<&str> = owners
            .iter()
            .filter_map(|owner| self.own_scope_key(owner))
            .collect();
        let styles = reached_scopes.into_iter().filter_map(|name| {
            let scope = self.scopes.get(name)?;
            scope
                .style_error
                .as_ref()
                .map(|error| (scope.style_name.as_str(), error))
        });
        let modules = owners
            .iter()
            .filter_map(|owner| self.module_slot(owner))
            .flat_map(|(name, slot)| {
                slot.error()
                    .into_iter()
                    .chain(slot.broken())
                    .map(move |error| (name, error))
            });
        styles.chain(modules).collect()
    }

    /// The entry in `self.scopes` that `key` itself is, is a mounted copy of,
    /// or is a component inside — stopping at a mounted mod rather than
    /// climbing to whatever mounted it, so a mod mounted by another entry
    /// never carries that host entry's stylesheet error across namespaces.
    fn own_scope_key<'a>(&'a self, mut key: &'a str) -> Option<&'a str> {
        for _ in 0..MAX_OWNERS {
            if let Some((name, _)) = self.scopes.get_key_value(key) {
                return Some(name.as_str());
            }
            let mounted = self.instances.get(key)?;
            if mounted.owner.starts_with(DEMO) {
                return None;
            }
            match &mounted.of {
                InstanceOf::Mod(name) => {
                    return self.scopes.get_key_value(name).map(|(k, _)| k.as_str());
                },
                InstanceOf::Component(_) => key = &mounted.owner,
            }
        }
        None
    }

    /// The shell, mod, or non-demo instance slot for `owner`, if any.
    fn module_slot(&self, owner: &str) -> Option<(&str, &Slot)> {
        if owner == SHELL {
            Some((SHELL, &self.shell))
        } else if let Some((key, mounted)) = self.instances.get_key_value(owner) {
            (!mounted.owner.starts_with(DEMO)).then_some((key.as_str(), &mounted.slot))
        } else {
            self.mods
                .get_key_value(owner)
                .map(|(name, slot)| (name.as_str(), slot))
        }
    }

    /// The scope the module or instance `key` draws in: its entry's, or that
    /// of whatever drew it. A package's reaches its mod and the components in
    /// it, and no other mod mounted there.
    fn scope_of(&self, key: &str) -> Option<&Scope> {
        let mut key = key;
        let mut in_another = false;
        for _ in 0..MAX_OWNERS {
            let reaches = |scope: &&Scope| !(scope.package && in_another);
            if let Some(scope) = self.scopes.get(key).filter(reaches) {
                return Some(scope);
            }
            let mounted = self.instances.get(key)?;
            key = match &mounted.of {
                InstanceOf::Mod(name) if self.scopes.get(name).is_some_and(|one| reaches(&one)) => {
                    name
                },
                InstanceOf::Mod(_) => {
                    in_another = true;
                    &mounted.owner
                },
                InstanceOf::Component(_) => &mounted.owner,
            };
        }
        None
    }

    /// A capture only needs the sources. Avoid copying all scoped rules.
    pub(super) fn library_for(&self, key: &str) -> &Library {
        self.scope_of(key)
            .map_or(&self.library, |scope| &scope.library)
    }

    /// The components `key` may `use`, and the rules scoped to it.
    pub(super) fn scoped(&self, key: &str) -> (Library, Rules) {
        self.scope_of(key).map_or_else(
            || (self.library.clone(), Rules::default()),
            |scope| (scope.library.clone(), scope.rules.clone()),
        )
    }

    /// Reports external mod revisions after load and first view validation.
    pub fn on_entry_status(&mut self, callback: crate::entries::EntryStatuses) {
        self.entry_statuses = Some(callback);
        self.report_entries();
    }

    pub(super) fn report_entries(&self) {
        let Some(report) = &self.entry_statuses else {
            return;
        };
        for name in self.roots.external_entries().keys() {
            if let Some(status) = self.entry_status(name) {
                report(status);
            }
        }
    }

    /// The entry `name`'s status: its mod's load and view, its stylesheet,
    /// and what its views drew wrong.
    pub(super) fn status_of(&self, name: &str) -> crate::entries::EntryStatus {
        use crate::entries::{EntryKind, EntryState, EntryStatus};
        let slot = self.mods.get(name);
        let style_error = self
            .scopes
            .get(name)
            .and_then(|scope| scope.style_error.as_ref());
        let error = slot
            .and_then(Slot::error)
            .or(style_error)
            .map(ToString::to_string);
        EntryStatus {
            name: name.to_owned(),
            kind: EntryKind::Mod,
            state: if error.is_none() {
                EntryState::Ok
            } else if slot.is_some_and(|slot| slot.module.is_some()) {
                EntryState::Stale
            } else {
                EntryState::Failed
            },
            error,
            revision: self.roots.external_entries().get(name).map_or(0, revision),
            view_errors: self.entry_view_errors(name),
        }
    }
}

/// A hash of every file the entry's mod is made of.
pub(super) fn revision(entry: &crate::entries::Entry) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let files = [entry.mod_file(), entry.style_file()]
        .into_iter()
        .chain(entry.components().into_values());
    for path in files {
        path.hash(&mut hash);
        disk::read(&path).unwrap_or_default().hash(&mut hash);
    }
    hash.finish()
}

/// The `rules` of an entry's `style.luau`, read against the app's colors;
/// none without the file.
pub(crate) fn read_style(path: &Path, sheet: &Stylesheet) -> Result<Rules, Error> {
    let within = |error: Error| Error::new(format!("{}: {error}", path.display()));
    let source = match disk::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Rules::default());
        },
        Err(error) => return Err(within(Error::new(format!("cannot read: {error}")))),
    };
    (|| {
        let meter = Meter::default();
        let lua = vm::open("style", &meter, &Library::default(), vm::SMALL_MEMORY)?;
        let value = vm::text(&lua, &source, "style")
            .set_environment(vm::own_globals(&lua)?)
            .eval::<Value>()?;
        let Value::Table(table) = value else {
            return Err(Error::new("style.luau must return style { rules = { ... } }"));
        };
        for pair in table.pairs::<Value, Value>() {
            let (key, _) = pair?;
            if key.as_string().is_none_or(|key| key != "rules") {
                return Err(Error::new(format!(
                    "a miniapp's style.luau takes only `rules`, scoped to its mod, not `{}`; colors and fonts belong to the app",
                    key.to_string().unwrap_or_default()
                )));
            }
        }
        let rules = table.raw_get::<Value>("rules")?;
        if rules.is_nil() {
            return Ok(Rules::default());
        }
        Rules::read(&rules, &Cx::root(sheet.names()).key("rules"))
    })()
    .map_err(within)
}
