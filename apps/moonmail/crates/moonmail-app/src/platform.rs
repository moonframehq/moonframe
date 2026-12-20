//! OS-specific desktop services: user directories, system font discovery,
//! attachment preview, clipboard copy, credential prompts, DNS MX lookup, and
//! platform feature availability.
use {
    anyhow::{Context, Result},
    std::{
        ffi::OsString,
        fs::File,
        path::{Path, PathBuf},
    },
};

#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod imp;
#[cfg(target_os = "macos")]
#[path = "platform/macos.rs"]
mod imp;
#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
#[path = "platform/other.rs"]
mod imp;
#[cfg(target_os = "windows")]
#[path = "platform/windows.rs"]
mod imp;

pub const SUPPORTS_SPAMSIEVE: bool = cfg!(target_os = "macos");

pub fn default_reader_renderer() -> crate::reader_backend::Renderer {
    if cfg!(target_os = "macos") {
        crate::reader_backend::Renderer::Webkit
    } else {
        crate::reader_backend::Renderer::Native
    }
}

fn non_empty_env(get: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    get(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn resolve_home_dir(
    os: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    if os == "windows" {
        non_empty_env(&get, "USERPROFILE")
            .or_else(|| non_empty_env(&get, "HOME"))
            .or_else(|| {
                let drive = get("HOMEDRIVE").filter(|v| !v.is_empty())?;
                let path = get("HOMEPATH").filter(|v| !v.is_empty())?;
                let mut combined = drive;
                combined.push(path);
                Some(PathBuf::from(combined))
            })
    } else {
        non_empty_env(&get, "HOME")
    }
}

pub(crate) fn resolve_data_dir(
    os: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "macos" => resolve_home_dir(os, &get).map(|home| home.join("Library/Application Support")),
        "windows" => non_empty_env(&get, "LOCALAPPDATA")
            .or_else(|| non_empty_env(&get, "APPDATA"))
            .or_else(|| resolve_home_dir(os, &get).map(|home| home.join("AppData").join("Local"))),
        _ => non_empty_env(&get, "XDG_DATA_HOME")
            .or_else(|| resolve_home_dir(os, &get).map(|home| home.join(".local/share"))),
    }
}

pub(crate) fn resolve_config_dir(
    os: &str,
    get: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    match os {
        "windows" => non_empty_env(&get, "XDG_CONFIG_HOME")
            .or_else(|| non_empty_env(&get, "APPDATA"))
            .or_else(|| {
                resolve_home_dir(os, &get).map(|home| home.join("AppData").join("Roaming"))
            }),
        _ => non_empty_env(&get, "XDG_CONFIG_HOME")
            .or_else(|| resolve_home_dir(os, &get).map(|home| home.join(".config"))),
    }
}

pub fn home_dir() -> Option<PathBuf> {
    resolve_home_dir(std::env::consts::OS, |key| std::env::var_os(key))
}

pub fn data_dir() -> Result<PathBuf> {
    resolve_data_dir(std::env::consts::OS, |key| std::env::var_os(key))
        .context("User data directory is unset; set MOONMAIL_DATA_DIR")
}

pub fn config_dir() -> PathBuf {
    resolve_config_dir(std::env::consts::OS, |key| std::env::var_os(key))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

pub fn installed_fonts() -> Vec<String> {
    normalize_fonts(imp::installed_fonts())
}

fn normalize_fonts(raw: Vec<String>) -> Vec<String> {
    let mut families: Vec<String> = raw
        .into_iter()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty() && !name.starts_with('.') && name.len() <= 100)
        .collect();
    families.sort_by_key(|name| name.to_lowercase());
    families.dedup();
    families.insert(0, ".AppleSystemUIFont".into());
    families
}

const SAFE_EXTERNAL_PREVIEW_EXTENSIONS: &[&str] = &[
    // keep-sorted start
    "avif", "bmp", "flac", "gif", "heic", "jpeg", "jpg", "log", "m4a", "md", "mov", "mp3", "mp4",
    "ogg", "pdf", "png", "tif", "tiff", "txt", "wav", "webm", "webp",
    // keep-sorted end
];

const UNSAFE_PREVIEW_MESSAGE: &str = "Preview is only available for images, PDFs, plain text, and audio/video on this platform; use Save As… instead";

fn is_safe_external_media_type(media_type: &str) -> bool {
    let base = media_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if base.is_empty() || base == "application/octet-stream" {
        return true;
    }
    if base == "image/svg+xml" {
        return false;
    }
    base == "application/pdf"
        || matches!(base.as_str(), "text/plain" | "text/markdown")
        || base.starts_with("image/")
        || base.starts_with("audio/")
        || base.starts_with("video/")
}

fn has_executable_magic(bytes: &[u8]) -> bool {
    // Reject PE/MZ, ELF, Mach-O, shebang scripts, and Windows Shell Link (.lnk).
    bytes.starts_with(b"MZ")
        || bytes.starts_with(b"\x7fELF")
        || bytes.starts_with(b"#!")
        || bytes.starts_with(b"L\x00\x00\x00\x01\x14\x02\x00")
        || bytes.starts_with(b"\xfe\xed\xfa\xce")
        || bytes.starts_with(b"\xfe\xed\xfa\xcf")
        || bytes.starts_with(b"\xce\xfa\xed\xfe")
        || bytes.starts_with(b"\xcf\xfa\xed\xfe")
}

/// Gate external-opener previews (`open::that_detached`) to known-safe
/// non-executable document, image, plain-text, and media types.
pub(crate) fn ensure_safe_external_preview(
    path: &Path,
    media_type: &str,
    bytes: Option<&[u8]>,
) -> Result<()> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    anyhow::ensure!(
        SAFE_EXTERNAL_PREVIEW_EXTENSIONS.contains(&ext.as_str())
            && is_safe_external_media_type(media_type)
            && bytes.is_none_or(|payload| !has_executable_magic(payload)),
        "{UNSAFE_PREVIEW_MESSAGE}"
    );
    Ok(())
}

/// Validate an attachment before extracting it for preview on platforms that
/// delegate previewing to the OS default opener instead of Quick Look.
pub fn validate_preview(filename: &str, media_type: &str, bytes: &[u8]) -> Result<()> {
    if cfg!(target_os = "macos") {
        return Ok(());
    }
    ensure_safe_external_preview(Path::new(filename), media_type, Some(bytes))
}

/// Open an extracted attachment for preview. On macOS Quick Look owns the temp
/// directory until the preview closes; elsewhere only safe non-executable types
/// are opened and the caller retains the returned `TempDir` so the external
/// viewer can read the file asynchronously.
pub fn preview_attachment(
    directory: tempfile::TempDir,
    path: PathBuf,
    media_type: &str,
) -> Result<Option<tempfile::TempDir>> {
    imp::preview_attachment(directory, path, media_type)
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn encode_windows_clip_utf16le(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 + text.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

pub fn copy_to_clipboard(text: &str) -> Result<()> {
    imp::copy_to_clipboard(text)
}

pub fn prompt_password(email: &str) -> Result<moonmail_network::SecretString> {
    imp::prompt_password(email)
}

pub fn session_name() -> String {
    imp::session_name()
}

pub fn lookup_mx(domain: &str) -> Option<String> {
    imp::lookup_mx(domain)
}

pub fn run_spamsieve_script(input: File, script: &str, operation: &str) -> Result<Vec<u8>> {
    imp::run_spamsieve_script(input, script, operation)
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn parse_windows_nslookup_mx(output: &str) -> String {
    let mut lines = Vec::new();
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        let Some(pref_pos) = lower.find("mx preference =") else {
            continue;
        };
        let Some(host_pos) = lower.find("mail exchanger =") else {
            continue;
        };
        let pref = line[pref_pos + "mx preference =".len()..host_pos]
            .trim()
            .trim_end_matches(',')
            .trim();
        let host = line[host_pos + "mail exchanger =".len()..].trim();
        if pref.parse::<u16>().is_ok() && !host.is_empty() {
            lines.push(format!("{pref} {host}"));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[test]
    fn directories_follow_macos_linux_and_windows_conventions() {
        assert_eq!(
            resolve_data_dir("macos", env(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from("/Users/alice/Library/Application Support"))
        );
        assert_eq!(
            resolve_config_dir("macos", env(&[("HOME", "/Users/alice")])),
            Some(PathBuf::from("/Users/alice/.config"))
        );

        assert_eq!(
            resolve_data_dir(
                "linux",
                env(&[("HOME", "/home/alice"), ("XDG_DATA_HOME", "/data")])
            ),
            Some(PathBuf::from("/data"))
        );
        assert_eq!(
            resolve_data_dir(
                "linux",
                env(&[("HOME", "/home/alice"), ("XDG_DATA_HOME", "")])
            ),
            Some(PathBuf::from("/home/alice/.local/share"))
        );
        assert_eq!(
            resolve_config_dir(
                "linux",
                env(&[("HOME", "/home/alice"), ("XDG_CONFIG_HOME", "/cfg")])
            ),
            Some(PathBuf::from("/cfg"))
        );
        assert_eq!(
            resolve_config_dir("linux", env(&[("HOME", "/home/alice")])),
            Some(PathBuf::from("/home/alice/.config"))
        );

        assert_eq!(
            resolve_data_dir(
                "windows",
                env(&[
                    ("LOCALAPPDATA", r"C:\Users\alice\AppData\Local"),
                    ("APPDATA", r"C:\Users\alice\AppData\Roaming"),
                ])
            ),
            Some(PathBuf::from(r"C:\Users\alice\AppData\Local"))
        );
        assert_eq!(
            resolve_data_dir(
                "windows",
                env(&[("APPDATA", r"C:\Users\alice\AppData\Roaming")])
            ),
            Some(PathBuf::from(r"C:\Users\alice\AppData\Roaming"))
        );
        assert_eq!(
            resolve_data_dir("windows", env(&[("USERPROFILE", r"C:\Users\alice")])),
            Some(
                PathBuf::from(r"C:\Users\alice")
                    .join("AppData")
                    .join("Local")
            )
        );
        assert_eq!(
            resolve_config_dir(
                "windows",
                env(&[("APPDATA", r"C:\Users\alice\AppData\Roaming")])
            ),
            Some(PathBuf::from(r"C:\Users\alice\AppData\Roaming"))
        );
        assert_eq!(
            resolve_home_dir(
                "windows",
                env(&[("HOMEDRIVE", "C:"), ("HOMEPATH", r"\Users\alice")])
            ),
            Some(PathBuf::from(r"C:\Users\alice"))
        );
    }

    #[test]
    fn windows_nslookup_mx_output_normalizes_to_priority_and_host() {
        let sample = "\
Server:  dns.local\r\n\
Address:  192.0.2.1\r\n\
\r\n\
Non-authoritative answer:\r\n\
example.org\tMX preference = 10, mail exchanger = in1-smtp.messagingengine.com\r\n\
example.org\tMX preference = 20, mail exchanger = in2-smtp.messagingengine.com\r\n";
        assert_eq!(
            parse_windows_nslookup_mx(sample),
            "10 in1-smtp.messagingengine.com\n20 in2-smtp.messagingengine.com"
        );
    }

    #[test]
    fn font_list_normalization_sorts_dedups_and_keeps_system_sentinel_first() {
        let normalized = normalize_fonts(vec![
            ".HiddenFont".into(),
            "  JetBrains Mono ".into(),
            "Arial".into(),
            "Arial".into(),
            "".into(),
            "x".repeat(101),
        ]);
        assert_eq!(
            normalized,
            vec![".AppleSystemUIFont", "Arial", "JetBrains Mono"]
        );
    }

    #[test]
    fn external_preview_allows_only_safe_non_executable_types() {
        for (name, mime, bytes) in [
            ("photo.png", "image/png", b"\x89PNG\r\n\x1a\n".as_slice()),
            ("report.PDF", "application/pdf", b"%PDF-1.7"),
            ("notes.txt", "text/plain; charset=utf-8", b"hello"),
            ("invoice.pdf", "application/octet-stream", b"%PDF-1.4"),
            ("clip.mp4", "video/mp4", b"\x00\x00\x00\x18ftypmp42"),
        ] {
            assert!(
                ensure_safe_external_preview(Path::new(name), mime, Some(bytes)).is_ok(),
                "expected safe preview for {name} ({mime})"
            );
        }

        for (name, mime, bytes) in [
            (
                "invoice.exe",
                "application/octet-stream",
                b"MZ\x90\x00".as_slice(),
            ),
            ("invoice.pdf.exe", "application/pdf", b"%PDF-1.7"),
            ("run.bat", "text/plain", b"echo hi"),
            ("run.cmd", "text/plain", b"echo hi"),
            ("details.scr", "application/octet-stream", b"data"),
            ("shortcut.lnk", "application/octet-stream", b"data"),
            ("script.ps1", "text/plain", b"Write-Host hi"),
            ("payload.msi", "application/octet-stream", b"data"),
            ("launch.desktop", "text/plain", b"[Desktop Entry]"),
            ("install.sh", "text/x-shellscript", b"#!/bin/sh"),
            ("page.html", "text/html", b"<html></html>"),
            ("vector.svg", "image/svg+xml", b"<svg/>"),
            (
                "macro.docm",
                "application/vnd.ms-word.document.macroEnabled.12",
                b"PK",
            ),
            (
                "prices.csv",
                "text/csv",
                b"=WEBSERVICE(\"http://evil.example\")",
            ),
            ("notes.txt", "text/csv", b"a,b\n1,2"),
            ("README", "text/plain", b"no extension"),
            ("notes.txt", "text/html", b"<html></html>"),
            ("notes.txt", "image/svg+xml", b"<svg/>"),
            ("notes.txt", "text/plain", b"MZ\x90\x00pe disguised as txt"),
            ("notes.txt", "text/plain", b"\x7fELFelf disguised as txt"),
            ("notes.txt", "text/plain", b"#!/bin/sh\necho hi"),
            (
                "notes.txt",
                "text/plain",
                b"L\x00\x00\x00\x01\x14\x02\x00lnk",
            ),
        ] {
            assert!(
                ensure_safe_external_preview(Path::new(name), mime, Some(bytes)).is_err(),
                "expected preview rejection for {name} ({mime})"
            );
        }
    }

    #[test]
    fn windows_clipboard_encodes_utf16le_with_bom() -> Result<()> {
        let sample = "Safety report: Renée — 日本語 🌙\r\nOK";
        let encoded = encode_windows_clip_utf16le(sample);
        assert_eq!(&encoded[..2], &[0xFF, 0xFE]);
        let (pairs, remainder) = encoded[2..].as_chunks::<2>();
        assert!(remainder.is_empty());
        let units: Vec<u16> = pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
        assert_eq!(String::from_utf16(&units)?, sample);
        Ok(())
    }
}
