//! Editing a file of the open project: its exact text, and saving it.
//!
//! What the code view reads is made to be shown (tabs as spaces, long lines
//! cut), so an editor asks for the text itself, with a `version` naming what
//! it read. A save says which version it was made from, and one whose file
//! has changed since, by an agent perhaps, is refused rather than undone.

use {
    crate::open::{contained, inside},
    serde_json::{Value, json},
    std::{
        fs,
        hash::{DefaultHasher, Hash as _, Hasher as _},
        io::Write as _,
        path::{Path, PathBuf},
    },
};

/// The largest file edited, in bytes: every edit carries the whole text.
pub(crate) const MAX_EDITED: usize = 256 * 1024;

/// Names what a file held.
pub(crate) fn version(raw: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    raw.hash(&mut hasher);
    format!("{:016x}-{}", hasher.finish(), raw.len())
}

/// `raw` as an editor takes and gives it back unchanged: UTF-8 with plain
/// line ends, no NUL, and not too large. Otherwise it is only shown.
pub(crate) fn editable(raw: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(raw).ok()?;
    let plain = !text.contains(['\0', '\r']);
    (plain && raw.len() <= MAX_EDITED).then_some(text)
}

/// A save asked for.
pub(crate) struct Save<'a> {
    /// The file, from the project's root.
    pub(crate) path: &'a str,
    pub(crate) text: &'a str,
    /// The version it was made from; `None` writes over whatever is there.
    pub(crate) base: Option<&'a str>,
}

/// The file `rel` really is, links followed, when it may be edited: inside
/// the project and none of git's own.
fn target(root: &str, rel: &str) -> Option<PathBuf> {
    let full = format!("{root}/{rel}");
    if rel.is_empty() || !inside(rel) || !contained(root, &full) {
        return None;
    }
    let real = fs::canonicalize(full).ok()?;
    let within = real.strip_prefix(fs::canonicalize(root).ok()?).ok()?;
    let gits = within
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"));
    (!gits && real.is_file()).then_some(real)
}

/// Writes `bytes` beside `file` and moves them there, so it is never seen
/// half written, keeping its permissions.
fn replace(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = file.parent().unwrap_or_else(|| Path::new("."));
    let mut new = tempfile::Builder::new()
        .prefix(".moonframe-")
        .tempfile_in(folder)?;
    new.write_all(bytes)?;
    new.as_file().sync_all()?;
    fs::set_permissions(new.path(), fs::metadata(file)?.permissions())?;
    new.persist(file).map_err(|error| error.error)?;
    Ok(())
}

/// Saves a file of the project at `root`: `{ ok, version }`, or `{ ok =
/// false, error, conflict }`.
pub(crate) fn save(root: &str, save: &Save) -> Value {
    let refused =
        |error: &str, conflict: bool| json!({ "ok": false, "error": error, "conflict": conflict });
    let Some(file) = target(root, save.path) else {
        return refused("This file is gone, or is not one of the project's", false);
    };
    if editable(save.text.as_bytes()).is_none() {
        return refused("Too large to save here", false);
    }
    let there = match fs::read(&file) {
        Ok(there) => there,
        Err(error) => return refused(&error.to_string(), false),
    };
    let saved = version(save.text.as_bytes());
    if there == save.text.as_bytes() {
        return json!({ "ok": true, "version": saved });
    }
    if save.base.is_some_and(|base| base != version(&there)) {
        return refused("The file changed since it was opened", true);
    }
    match replace(&file, save.text.as_bytes()) {
        Ok(()) => json!({ "ok": true, "version": saved }),
        Err(error) => refused(&error.to_string(), false),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn project() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/config"), "[core]\n").unwrap();
        fs::write(root.join("main.rs"), "fn main() {\n\tone();\n}\n").unwrap();
        let root = root.to_string_lossy().into_owned();
        (dir, root)
    }

    fn write(root: &str, path: &str, text: &str, base: Option<&str>) -> Value {
        save(root, &Save { path, text, base })
    }

    #[test]
    fn a_save_from_what_is_there_lands() {
        let (_dir, root) = project();
        let file = format!("{root}/main.rs");
        let base = version(&fs::read(&file).unwrap());
        let out = write(&root, "main.rs", "\ttwo\n", Some(&base));
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["version"], version(b"\ttwo\n"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "\ttwo\n");
        let left = fs::read_dir(&root).unwrap().count();
        assert_eq!(left, 2, "no temporary file stays");
    }

    #[test]
    fn a_save_never_undoes_what_someone_else_wrote() {
        let (_dir, root) = project();
        let file = format!("{root}/main.rs");
        let base = version(&fs::read(&file).unwrap());
        fs::write(&file, "theirs").unwrap();
        let out = write(&root, "main.rs", "mine", Some(&base));
        assert_eq!(
            (&out["ok"], &out["conflict"]),
            (&json!(false), &json!(true))
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
        // Asked to all the same, it does.
        assert_eq!(write(&root, "main.rs", "mine", None)["ok"], true);
        assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    }

    #[test]
    fn only_files_of_the_project_that_are_there_are_saved() {
        let (dir, root) = project();
        fs::write(dir.path().join("secret"), "s").unwrap();
        for path in [
            "",
            "../secret",
            "/etc/hosts",
            ".git/config",
            ".GIT/config",
            "new.rs",
        ] {
            assert_eq!(write(&root, path, "x", None)["ok"], false, "{path}");
        }
        assert_eq!(fs::read_to_string(dir.path().join("secret")).unwrap(), "s");
        assert!(!Path::new(&root).join("new.rs").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_project_is_not_followed_and_permissions_stay() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let (dir, root) = project();
        let secret = dir.path().join("secret");
        fs::write(&secret, "s").unwrap();
        symlink(&secret, format!("{root}/out")).unwrap();
        symlink(".git/config", format!("{root}/hidden")).unwrap();
        assert_eq!(write(&root, "out", "x", None)["ok"], false);
        assert_eq!(write(&root, "hidden", "x", None)["ok"], false);
        assert_eq!(fs::read_to_string(&secret).unwrap(), "s");
        let script = format!("{root}/run.sh");
        fs::write(&script, "a").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(write(&root, "run.sh", "b", None)["ok"], true);
        let mode = fs::metadata(&script).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    #[test]
    fn only_text_that_comes_back_unchanged_is_editable() {
        assert_eq!(editable(b"a\tb\n"), Some("a\tb\n"));
        for raw in [&b"a\r\n"[..], b"a\0b", b"\xff\xfe"] {
            assert_eq!(editable(raw), None);
        }
        assert_eq!(editable(&vec![b'a'; MAX_EDITED + 1]), None);
    }
}
