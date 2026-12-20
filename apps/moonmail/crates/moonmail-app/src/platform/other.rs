use {
    anyhow::{Context, Result},
    moonmail_network::SecretString,
    std::{fs::File, path::PathBuf},
};

pub(super) fn installed_fonts() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let families: Vec<String> = db
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();
    if families.is_empty() {
        vec!["Helvetica".into(), "Menlo".into()]
    } else {
        families
    }
}

pub(super) fn preview_attachment(
    directory: tempfile::TempDir,
    path: PathBuf,
    media_type: &str,
) -> Result<Option<tempfile::TempDir>> {
    super::ensure_safe_external_preview(&path, media_type, None)?;
    open::that_detached(&path).context("Could not open attachment with the default viewer")?;
    Ok(Some(directory))
}

pub(super) fn copy_to_clipboard(_text: &str) -> Result<()> {
    anyhow::bail!("Clipboard copy is not supported on this platform")
}

pub(super) fn prompt_password(email: &str) -> Result<SecretString> {
    anyhow::bail!("Enter the app password from a terminal with `moonmail password {email}`")
}

pub(super) fn session_name() -> String {
    std::env::consts::OS.to_owned()
}

pub(super) fn lookup_mx(_domain: &str) -> Option<String> {
    None
}

pub(super) fn run_spamsieve_script(
    _input: File,
    _script: &str,
    _operation: &str,
) -> Result<Vec<u8>> {
    anyhow::bail!("SpamSieve requires macOS")
}
