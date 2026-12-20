//! OS-specific desktop services: user directories, system font discovery,
//! attachment preview, clipboard copy, credential prompts, DNS MX lookup, and
//! platform feature availability.
use {
    anyhow::{Context, Result},
    std::{ffi::OsString, fs::File, path::PathBuf},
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

/// Open an extracted attachment for preview. On macOS Quick Look owns the temp
/// directory until the preview closes; elsewhere the caller retains the
/// returned `TempDir` so the external viewer can read the file asynchronously.
pub fn preview_attachment(
    directory: tempfile::TempDir,
    path: PathBuf,
) -> Result<Option<tempfile::TempDir>> {
    imp::preview_attachment(directory, path)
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
}
