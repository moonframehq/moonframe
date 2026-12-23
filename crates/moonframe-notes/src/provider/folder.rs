//! Where the vault is: `[settings] vault`, else the one last opened (kept
//! per profile), else `~/Commonplace`.

use {
    moonframe_providers::{Handle, profile, to_json},
    serde_json::Value,
    std::{
        env, fs,
        path::{Path, PathBuf},
    },
};

fn home() -> PathBuf {
    PathBuf::from(
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .unwrap_or_default(),
    )
}

pub(super) fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// The file remembering the vault last opened, per profile.
fn memory(host: &Handle) -> PathBuf {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home().join(".local/share"));
    let name: String = profile()
        .unwrap_or(host.name())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    data.join("moonframe").join(name).join("notes-vault")
}

pub(super) fn remember(host: &Handle, root: &Path) {
    let file = memory(host);
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let _ = fs::write(file, root.display().to_string());
}

pub(super) fn vault_folder(host: &Handle) -> PathBuf {
    if let Some(path) = to_json(host.settings())
        .get("vault")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
    {
        return expand(path);
    }
    if let Ok(remembered) = fs::read_to_string(memory(host)) {
        let remembered = PathBuf::from(remembered.trim());
        if remembered.is_dir() {
            return remembered;
        }
    }
    home().join("Commonplace")
}
