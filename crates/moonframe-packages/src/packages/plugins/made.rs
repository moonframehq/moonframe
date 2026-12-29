//! What a plugin is made of, and how big it is: said in its row, before it is
//! installed and after.

use {
    super::bundled::plugin_files,
    crate::space::in_words,
    std::{
        collections::BTreeSet,
        fs,
        path::{Component, Path},
    },
};

/// What a plugin is made of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Made {
    kinds: BTreeSet<Kind>,
    /// Its own files' lengths, in bytes, without git's and a build's; none
    /// if any could not be read, as the rest would look like all of it.
    size: Option<u64>,
}

/// What runs in a plugin, in the order it is said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Luau,
    /// A provider that runs sandboxed, whether it comes built or as source.
    Wasm,
    /// A provider that is in the app already: the plugin only turns it on,
    /// so its size does not count it.
    Native,
    /// A command of the user's computer, a script the plugin brings, or
    /// whatever listens on a socket it connects to.
    Program,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Self::Luau => "Luau",
            Self::Wasm => "Wasm",
            Self::Native => "built-in Rust",
            Self::Program => "program",
        }
    }

    /// Of the provider in `folder`; none for one that runs nothing itself,
    /// or that cannot be read.
    fn of_provider(folder: &Path) -> Option<Self> {
        let text = fs::read_to_string(folder.join("provider.toml")).ok()?;
        let table: toml::Table = toml::from_str(&text).ok()?;
        match table.get("kind")?.as_str()? {
            "wasm" => Some(Self::Wasm),
            "native" => Some(Self::Native),
            "process" | "socket" => Some(Self::Program),
            _ => None,
        }
    }
}

impl Made {
    /// Reads the plugin in `folder`; not for the main thread.
    pub fn of(folder: &Path) -> Self {
        let mut made = Self::default();
        let files = match plugin_files(folder) {
            Ok(files) => files,
            Err(error) => {
                tracing::warn!("{}: {error}", folder.display());
                return made;
            },
        };
        // A link counts as itself: what it leads to is another's.
        made.size = (files.iter())
            .map(|file| Some(fs::symlink_metadata(folder.join(file)).ok()?.len()))
            .sum();
        for file in &files {
            let mut parts = file.components();
            if parts.next() != Some(Component::Normal("providers".as_ref())) {
                if file.extension().is_some_and(|end| end == "luau") {
                    made.kinds.insert(Kind::Luau);
                }
                continue;
            }
            // A provider's own Luau only declares types.
            if parts.as_path().components().count() == 2 && file.ends_with("provider.toml") {
                let provider = folder.join(file);
                made.kinds
                    .extend(provider.parent().and_then(Kind::of_provider));
            }
        }
        made
    }

    pub fn kinds(&self) -> impl Iterator<Item = Kind> {
        self.kinds.iter().copied()
    }

    /// Its own files' lengths, in bytes, if all could be read.
    pub fn size(&self) -> Option<u64> {
        self.size
    }

    /// `Luau + Wasm · 38 KB`.
    pub fn words(&self) -> String {
        let size = self
            .size
            .map_or_else(|| "size unknown".to_owned(), in_words);
        if self.kinds.is_empty() {
            return size;
        }
        let kinds: Vec<_> = self.kinds.iter().map(|kind| kind.words()).collect();
        format!("{} · {size}", kinds.join(" + "))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, body: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    #[test]
    fn a_plugin_says_what_it_is_made_of_and_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(Made::of(root).words(), "None");
        write(root, "mods/one/main.luau", &"a".repeat(4000));
        assert_eq!(Made::of(root).words(), "Luau · 4 KB");
        // Neither git's files nor a build's are the plugin's.
        write(root, ".git/objects/pack", &"a".repeat(90_000));
        write(root, "providers/sky/target/out", &"a".repeat(90_000));
        write(root, "providers/sky/src/lib.rs", &"a".repeat(6000));
        write(root, "providers/sky/provider.toml", "kind = \"wasm\"");
        assert_eq!(Made::of(root).words(), "Luau + Wasm · 10 KB");
        write(root, "providers/notes/provider.toml", "kind = \"native\"");
        write(
            root,
            "providers/list/provider.toml",
            "kind = \"process\"\ncommand = [\"ls\"]",
        );
        write(root, "providers/broken/provider.toml", "kind =");
        let words = Made::of(root).words();
        assert_eq!(words, "Luau + Wasm + built-in Rust + program · 10 KB");
    }

    #[test]
    fn a_provider_that_connects_to_a_program_says_so() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "mods/one/main.luau", "");
        let relay = "kind = \"socket\"\nsocket = \"relay.sock\"";
        write(dir.path(), "providers/relay/provider.toml", relay);
        let kinds: Vec<_> = Made::of(dir.path()).kinds().collect();
        assert_eq!(kinds, [Kind::Luau, Kind::Program]);
    }

    #[test]
    fn a_plugin_that_cannot_be_read_has_no_size() {
        let dir = tempfile::tempdir().unwrap();
        let gone = Made::of(&dir.path().join("gone"));
        assert_eq!(gone.size(), None);
        assert_eq!(gone.words(), "size unknown");
        assert_eq!(Made::of(dir.path()).size(), Some(0));
    }

    #[test]
    fn a_provider_alone_is_not_luau_for_the_types_it_declares() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "providers/sky/provider.toml",
            "kind = \"wasm\"\n",
        );
        write(
            dir.path(),
            "providers/sky/types.luau",
            "export type Sky = {}",
        );
        assert_eq!(Made::of(dir.path()).words(), "Wasm · Under 1 KB");
    }
}
