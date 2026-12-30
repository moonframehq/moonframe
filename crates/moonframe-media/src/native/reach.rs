//! Which files a component may have opened. Code an agent wrote names them,
//! so they are only those of the app itself, the movies saved here, and what
//! the user gave the window that draws it, or a mod in `[settings] givers`
//! (the chat): never what another window or mod was given.

use {
    moonframe_providers::{Components, given, owner},
    serde_json::Value,
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
    },
};

/// Who asks, and whose files are theirs too.
pub struct Who<'a> {
    pub from: &'a str,
    pub givers: &'a Components,
}

impl Who<'_> {
    /// Whether what was given `to` is this one's to open.
    fn has(&self, to: &str) -> bool {
        window(to) == window(self.from) || self.givers.allows(to)
    }
}

/// The mod `key` belongs to, whichever of its views: `window-1#shown/a#b` is
/// `window-1`.
fn window(key: &str) -> &str {
    let owner = owner(key);
    owner.split('#').next().unwrap_or(owner)
}

/// The files `message` names, each with the one it leads to, links followed:
/// what the engine holds it to when it opens it. Or those a component may not
/// open: outside `folders`, and not given to `who`. One that isn't there is
/// told alike, so that asking says nothing of it.
pub fn vetted(
    message: &Value,
    folders: &[PathBuf],
    who: &Who,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let folders: Vec<PathBuf> = folders
        .iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .collect();
    let mut paths = Vec::new();
    named(message, &mut paths);
    paths.sort_unstable();
    paths.dedup();
    let (mut files, mut refused) = (BTreeMap::new(), Vec::new());
    for path in paths {
        match real(Path::new(path), &folders, who) {
            Some(real) => {
                files.insert(path.to_owned(), real);
            },
            None => refused.push(path.to_owned()),
        }
    }
    if refused.is_empty() {
        Ok(files)
    } else {
        Err(refused)
    }
}

/// The file `path` leads to, if it may be opened.
fn real(path: &Path, folders: &[PathBuf], who: &Who) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let real = path.canonicalize().ok()?;
    let may = folders.iter().any(|folder| real.starts_with(folder))
        || given::given(&real, |to| who.has(to));
    may.then(|| real.to_str().map(str::to_owned)).flatten()
}

/// Every file in `message`: each `path` at any depth, and what `probe` or a
/// bare string `peaks` names.
fn named<'a>(message: &'a Value, paths: &mut Vec<&'a str>) {
    match message {
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(path) if matches!(key.as_str(), "path" | "probe" | "peaks") => {
                        paths.push(path);
                    },
                    Value::Array(list) if key == "probe" => {
                        paths.extend(list.iter().filter_map(Value::as_str));
                    },
                    _ => named(value, paths),
                }
            }
        },
        Value::Array(list) => list.iter().for_each(|value| named(value, paths)),
        _ => {},
    }
}

/// The app's own folders, and `movies`, where what it saves goes.
pub fn folders(movies: Option<PathBuf>) -> Vec<PathBuf> {
    moonframe_providers::editable()
        .into_iter()
        .flat_map(|app| app.layers.iter().map(|(_, folder)| folder.clone()))
        .chain(movies)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn a_component_opens_the_apps_files_and_the_users_picks_only() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::create_dir(dir.path().join("own")).unwrap();
        for name in ["own/a.mp4", "private.mov", "picked.mov"] {
            std::fs::write(at(name), "").unwrap();
        }
        let picked = Path::new(&at("picked.mov")).canonicalize().unwrap();
        given::give("window-1#shown/clip-editor#a", &picked);
        let folders = [dir.path().join("own")];
        let givers: Components = ["shell/agent-chat"].into_iter().collect();
        let asks = |from: &str, message: &Value| {
            let givers = &givers;
            vetted(message, &folders, &Who { from, givers })
                .err()
                .unwrap_or_default()
        };
        let refused = |message: Value| asks("window-1/clip-editor#b", &message);
        assert!(refused(json!({ "clip": { "path": at("own/a.mp4") } })).is_empty());
        assert!(refused(json!({ "still": { "path": at("picked.mov"), "at": 1 } })).is_empty());
        assert!(refused(json!({ "play": true })).is_empty());
        let private = at("private.mov");
        for message in [
            json!({ "clip": { "path": private } }),
            json!({ "still": { "path": private, "at": 1 } }),
            json!({ "probe": private }),
            json!({ "probe": [at("own/a.mp4"), private] }),
            json!({ "peaks": private }),
            json!({ "peaks": { "path": private, "rate": 50 } }),
            json!({ "cut": { "shots": [{ "path": at("own/a.mp4") }, { "path": private }] } }),
            json!({ "cut": { "shots": [], "music": { "path": private } } }),
        ] {
            assert_eq!(
                refused(message.clone()),
                std::slice::from_ref(&private),
                "{message}"
            );
        }
        // Another window's, or another mod's, is not this one's; the chat's is.
        let picked = at("picked.mov");
        let clip = json!({ "clip": { "path": picked } });
        let other = "window-2#shown/clip-editor#a";
        assert_eq!(asks(other, &clip), std::slice::from_ref(&picked));
        let real = Path::new(&picked).canonicalize().unwrap();
        for to in [
            "folder-browser",
            "shell/open-copy#a",
            "acme:shell/agent-chat#a",
        ] {
            given::give(to, &real);
        }
        assert_eq!(asks(other, &clip), [picked]);
        given::give("shell/agent-chat#talk-1", &real);
        assert!(asks(other, &clip).is_empty());
        // Neither a way round nor whether a file is there.
        for path in [at("own/../private.mov"), at("gone.mov"), "a.mp4".into()] {
            assert_eq!(refused(json!({ "clip": { "path": path } })), [path]);
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&private, at("own/link.mov")).unwrap();
            let link = at("own/link.mov");
            assert_eq!(refused(json!({ "probe": [link] })), [link]);
        }
    }

    #[test]
    fn plugin_file_grants_stay_isolated_by_calling_mod() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("take.mov");
        std::fs::write(&file, "").unwrap();
        let real = file.canonicalize().unwrap();
        let path = real.to_string_lossy().into_owned();
        given::give("studio#shown/studio-film#film/clip-editor#main", &real);
        let givers = Components::default();
        let clip = json!({ "clip": { "path": path } });
        let asks = |from: &str| {
            vetted(&clip, &[], &Who {
                from,
                givers: &givers,
            })
            .is_ok()
        };
        assert!(asks("studio#shown/clip-editor#main"));
        assert!(asks("studio#shown/studio-film#other/clip-editor#b"));
        assert!(!asks("other#shown/clip-editor#main"));
        assert!(!asks("window-3#shown/clip-editor#main"));
        assert!(!asks("acme:studio#shown/clip-editor#main"));
    }
}
