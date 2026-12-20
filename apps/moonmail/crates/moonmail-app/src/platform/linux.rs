use {
    anyhow::{Context, Result},
    moonmail_network::{ExposeSecret, SecretString},
    std::{
        fs::File,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    },
};

const FALLBACK_FONTS: &[&str] = &[
    "DejaVu Sans",
    "DejaVu Sans Mono",
    "JetBrains Mono",
    "Liberation Sans",
    "Noto Sans",
];

pub(super) fn installed_fonts() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let families: Vec<String> = db
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();
    if families.is_empty() {
        FALLBACK_FONTS.iter().map(|&name| name.to_owned()).collect()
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

fn pipe_clipboard(program: &str, args: &[&str], text: &str) -> Result<bool> {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    Ok(child.wait()?.success())
}

pub(super) fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut candidates: Vec<(&str, &[&str])> = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        candidates.push(("wl-copy", &[]));
    }
    candidates.push(("xclip", &["-selection", "clipboard"]));
    candidates.push(("xsel", &["--clipboard", "--input"]));
    for (program, args) in candidates {
        if pipe_clipboard(program, args, text)? {
            return Ok(());
        }
    }
    anyhow::bail!("Install wl-copy, xclip, or xsel to copy to the clipboard on Linux")
}

pub(super) fn prompt_password(email: &str) -> Result<SecretString> {
    let prompt = format!("Enter the account credential for {email}");
    let candidates: [(&str, Vec<&str>); 2] = [
        ("zenity", vec!["--password", "--title=Connect to Moonmail"]),
        (
            "kdialog",
            vec!["--password", &prompt, "--title", "Connect to Moonmail"],
        ),
    ];
    for (program, args) in candidates {
        match Command::new(program).args(&args).output() {
            Ok(output) => {
                anyhow::ensure!(output.status.success(), "Account connection cancelled");
                let password = SecretString::from(
                    String::from_utf8(output.stdout)
                        .map_err(|_| anyhow::anyhow!("Invalid credential encoding"))?,
                );
                let entered = password.expose_secret().trim_end_matches(['\r', '\n']);
                anyhow::ensure!(!entered.is_empty(), "Enter an app password");
                return Ok(entered.into());
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
    }
    anyhow::bail!(
        "No graphical password dialog found (install zenity or kdialog, or run `moonmail password {email}` in a terminal)"
    )
}

pub(super) fn session_name() -> String {
    if let Ok(kind) = std::env::var("XDG_SESSION_TYPE")
        && !kind.trim().is_empty()
    {
        return kind.trim().to_owned();
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "wayland".to_owned()
    } else if std::env::var_os("DISPLAY").is_some() {
        "x11".to_owned()
    } else {
        "headless".to_owned()
    }
}

pub(super) fn lookup_mx(domain: &str) -> Option<String> {
    for program in ["dig", "/usr/bin/dig"] {
        let Ok(output) = Command::new(program)
            .args(["+short", "+time=2", "+tries=1", "MX", domain])
            .output()
        else {
            continue;
        };
        if output.status.success() {
            return Some(String::from_utf8_lossy(&output.stdout).into_owned());
        }
    }
    None
}

pub(super) fn run_spamsieve_script(
    _input: File,
    _script: &str,
    _operation: &str,
) -> Result<Vec<u8>> {
    anyhow::bail!("SpamSieve requires macOS")
}
