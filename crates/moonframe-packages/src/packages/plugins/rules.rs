//! What the user's files say of each package: which are on, and what each may
//! do. Kept apart by package, so turning one on can be told from more.

use {
    super::super::{FILE as LIST_FILE, replaced::REPLACES_FILE, unasked::UNASKED_FILE},
    moonframe_providers::CAPABILITIES_FILE,
    std::{collections::BTreeMap, fs, io::ErrorKind, path::Path},
};

/// The files read.
pub(super) const FILES: [&str; 4] = [LIST_FILE, REPLACES_FILE, CAPABILITIES_FILE, UNASKED_FILE];

/// Each file's lines, by the package id or place they are about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Rules(BTreeMap<(&'static str, String), Vec<String>>);

impl Rules {
    pub(super) fn read(own: &Path) -> Result<Self, String> {
        let mut rules = Self::default();
        for file in FILES {
            let path = own.join(file);
            let said = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(said(&error)),
            };
            let table = text.parse::<toml::Table>().map_err(|error| said(&error))?;
            for (name, value) in table {
                rules.add(file, &name, value);
            }
        }
        Ok(rules)
    }

    fn add(&mut self, file: &'static str, name: &str, value: toml::Value) {
        let mut add = |about: &str, value: &toml::Value| {
            let lines = self.0.entry((file, about.to_owned())).or_default();
            lines.push(format!("{name}: {value}"));
        };
        match value {
            // By id, or by place.
            toml::Value::Table(table) => {
                for (about, value) in table {
                    add(&about, &value);
                }
            },
            toml::Value::Array(all) => {
                for value in all {
                    // The ids of plugins.
                    if let (UNASKED_FILE, Some(id)) = (file, value.as_str()) {
                        add(id, &value);
                        continue;
                    }
                    let folder = value.get("folder").and_then(toml::Value::as_str);
                    add(folder.unwrap_or_default(), &value);
                }
            },
            value => add("", &value),
        }
    }

    /// Whether all that differs from `before` is about the package `id`, in
    /// `place`. Its tools going unasked never is: only the user says so.
    pub(super) fn only(&self, id: &str, place: &str, before: &Self) -> bool {
        let its = |name: &(&str, String)| {
            let (file, about) = name;
            if *file == UNASKED_FILE {
                return about == id && !self.0.contains_key(name);
            }
            if *file == LIST_FILE {
                return about == id;
            }
            (about.strip_prefix(place)).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let mut names = self.0.keys().chain(before.0.keys());
        names.all(|name| its(name) || self.0.get(name) == before.0.get(name))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_about_another_package_is_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let read = |list: &str, may: &str| {
            fs::write(dir.path().join(LIST_FILE), list).unwrap();
            fs::write(dir.path().join(CAPABILITIES_FILE), may).unwrap();
            Rules::read(dir.path()).unwrap()
        };
        let list = |id: &str| format!("[package.\"{id}\"]\nurl = \"x\"\n");
        let may = |folder: &str| format!("[[provider]]\nname = \"x\"\nfolder = \"{folder}\"\n");
        let before = read("", "");
        let only = |now: Rules| now.only("bundled/a", "packages/bundled/a", &before);
        assert!(only(read(
            &list("bundled/a"),
            &may("packages/bundled/a/providers/x")
        )));
        assert!(!only(read(&list("bundled/ab"), "")));
        assert!(!only(read("", &may("packages/bundled/ab"))));
        let both = may("packages/bundled/a") + &may("/elsewhere");
        assert!(!only(read(&list("bundled/a"), &both)));
    }

    #[test]
    fn turning_one_on_never_lets_its_tools_go_unasked() {
        let dir = tempfile::tempdir().unwrap();
        let read = |ids: &str| {
            let text = format!("unasked = [{ids}]");
            fs::write(dir.path().join(UNASKED_FILE), text).unwrap();
            Rules::read(dir.path()).unwrap()
        };
        let (none, a) = (read(""), read("'local/a'"));
        let both = read("'local/a', 'local/b'");
        let only = |now: &Rules, before| now.only("local/a", "packages/local/a", before);
        assert!(!only(&a, &none));
        assert!(!only(&both, &a));
        // It starts over once it is removed; no other does.
        assert!(only(&none, &a));
        assert!(!only(&none, &both));
        assert!(only(&a, &a));
    }
}
