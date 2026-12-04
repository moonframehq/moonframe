//! Path confinement and atomic WAV file persistence for the `audio` provider.

use {
    moonframe_core::Data,
    moonframe_providers::to_json,
    serde_json::Value,
    std::{
        fs,
        io::Write as _,
        path::{Path, PathBuf},
    },
};

/// Uniform error for open failures so `open` cannot act as an existence oracle.
pub(crate) const OPEN_FAILED: &str = "Could not open WAV file";

pub(crate) fn read_allowed_folders(settings: &Data) -> Vec<PathBuf> {
    let json = to_json(settings);
    let Some(list) = json.get("folders").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(Value::as_str)
        .filter_map(|raw| expand_tilde(raw).canonicalize().ok())
        .filter(|path| path.is_dir())
        .collect()
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    match (trimmed.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        },
        _ => PathBuf::from(trimmed),
    }
}

fn has_wav_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

fn within_allowed(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

pub(crate) fn resolve_open_path(raw: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    if roots.is_empty() {
        return Err(OPEN_FAILED.into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(OPEN_FAILED.into());
    }
    let path = expand_tilde(trimmed);
    if !path.is_absolute() || !has_wav_extension(&path) {
        return Err(OPEN_FAILED.into());
    }
    // Reject symlinks directly so a link inside an allowed folder cannot reach out.
    let meta = fs::symlink_metadata(&path).map_err(|_| OPEN_FAILED.to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(OPEN_FAILED.into());
    }
    let canonical = path.canonicalize().map_err(|_| OPEN_FAILED.to_owned())?;
    if !within_allowed(&canonical, roots) || !has_wav_extension(&canonical) {
        return Err(OPEN_FAILED.into());
    }
    Ok(canonical)
}

pub(crate) fn resolve_save_path(
    raw: &str,
    roots: &[PathBuf],
) -> Result<(PathBuf, PathBuf), String> {
    if roots.is_empty() {
        return Err("No allowed audio folders configured in providers/audio/provider.toml".into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty save path".into());
    }
    let mut path = expand_tilde(trimmed);
    if !path.is_absolute() {
        return Err("Audio file paths must be absolute".into());
    }
    if path.extension().is_none() {
        path.set_extension("wav");
    } else if !has_wav_extension(&path) {
        return Err("Only .wav files may be saved".into());
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .ok_or("Invalid WAV file name")?
        .to_owned();
    let parent = path.parent().ok_or("Invalid save directory")?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|_| "Save folder does not exist or is not allowed".to_owned())?;
    if !within_allowed(&canonical_parent, roots) {
        return Err("Save path is outside the audio provider's allowed folders".into());
    }
    let target = canonical_parent.join(file_name);
    if let Ok(meta) = fs::symlink_metadata(&target)
        && (meta.file_type().is_symlink() || meta.is_dir())
    {
        return Err("Cannot overwrite a symlink or directory".into());
    }
    Ok((canonical_parent, target))
}

pub(crate) fn write_atomic(parent: &Path, target: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut temp = tempfile::Builder::new()
        .prefix(".moonframe-audio-")
        .suffix(".wav")
        .tempfile_in(parent)
        .map_err(|_| "Could not create temporary WAV file".to_owned())?;
    temp.write_all(bytes)
        .map_err(|_| "Could not write WAV data".to_owned())?;
    temp.flush()
        .map_err(|_| "Could not flush WAV file".to_owned())?;
    temp.persist(target)
        .map_err(|_| "Could not save WAV file".to_owned())?;
    Ok(())
}
