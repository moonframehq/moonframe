//! Whether FFmpeg is there for the engine, and the command that installs
//! it: the user runs it in a terminal of the app's, never the app.

use {
    super::locate::directories,
    serde_json::{Value, json},
    std::path::{Path, PathBuf},
};

/// The Homebrew formula to ask for: the newest the engine builds with.
const FORMULA: &str = "ffmpeg@7";
/// libavcodec's major versions the engine's bindings read, FFmpeg 5 to 7:
/// they import `avfft.h`, which 8 removed.
const OLDEST: &str = "--atleast-version=59";
const NEWEST: &str = "--max-version=61.999";
/// Where Homebrew lives, on Apple silicon and on Intel.
const ROOTS: &[&str] = &["/opt/homebrew", "/usr/local"];
/// Homebrew's own installer, as https://brew.sh gives it.
const HOMEBREW: &str = r#"/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)""#;

/// What the user has to run before a clip can play.
#[derive(Debug, PartialEq)]
pub(super) struct Install {
    command: String,
    /// It installs Homebrew, and FFmpeg comes after.
    homebrew: bool,
}

impl Install {
    /// To install `formula`, and pkg-config to build with when `tools`.
    fn new(roots: &[PathBuf], shell_finds_brew: bool, formula: &str, tools: bool) -> Self {
        let Some(brew) = roots
            .iter()
            .map(|root| root.join("bin/brew"))
            .find(|brew| brew.is_file())
        else {
            return Self {
                command: HOMEBREW.to_owned(),
                homebrew: true,
            };
        };
        let brew = if shell_finds_brew {
            "brew".to_owned()
        } else {
            brew.display().to_string()
        };
        let tools = if tools {
            " pkgconf"
        } else {
            ""
        };
        Self {
            command: format!("{brew} install {formula}{tools}"),
            homebrew: false,
        }
    }

    pub(super) fn command(&self) -> &str {
        &self.command
    }

    /// As `app.media` tells it.
    pub(super) fn state(&self) -> Value {
        json!({
            "ready": false,
            "state": "missing",
            "install": { "command": self.command, "homebrew": self.homebrew },
        })
    }
}

/// What to install before the engine can be built here, if anything. Only
/// Homebrew's way is known, so elsewhere the build says what it lacks.
pub(super) fn to_build() -> Option<Install> {
    if !cfg!(target_os = "macos") || std::env::var_os("PKG_CONFIG_PATH").is_some() {
        return None;
    }
    let tool = directories()
        .into_iter()
        .map(|dir| dir.join("pkg-config"))
        .find(|path| path.is_file());
    let library = older().is_some() || tool.as_deref().is_some_and(readable);
    if library && tool.is_some() {
        return None;
    }
    Some(Install::new(
        &roots(),
        shell_finds_brew(),
        FORMULA,
        tool.is_none(),
    ))
}

/// What to install for an engine already built that wants `formula`.
pub(super) fn to_run(formula: &str) -> Install {
    Install::new(&roots(), shell_finds_brew(), formula, false)
}

/// The formula an engine that did not start was looking for, from the line
/// macOS prints: `Library not loaded: /opt/homebrew/opt/ffmpeg@7/lib/…`.
pub(super) fn unloaded(line: &str) -> Option<String> {
    let path = line.split_once("Library not loaded: ")?.1;
    let formula = path.split_once("/opt/ffmpeg")?.1.split('/').next()?;
    match formula.strip_prefix('@') {
        None if formula.is_empty() => Some("ffmpeg".to_owned()),
        Some(version) if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) => {
            Some(format!("ffmpeg@{version}"))
        },
        _ => None,
    }
}

/// The pkg-config folder of a Homebrew FFmpeg the bindings can read. None
/// when the user named one themselves or has none, and the default is tried.
pub(super) fn older() -> Option<PathBuf> {
    if std::env::var_os("PKG_CONFIG_PATH").is_some() {
        return None;
    }
    ROOTS
        .iter()
        .flat_map(|root| {
            [7, 6, 5].map(|version| format!("{root}/opt/ffmpeg@{version}/lib/pkgconfig"))
        })
        .map(PathBuf::from)
        .find(|folder| folder.join("libavcodec.pc").is_file())
}

/// Whether the FFmpeg `tool` finds by itself is one the bindings read.
fn readable(tool: &Path) -> bool {
    [OLDEST, NEWEST].into_iter().all(|version| {
        std::process::Command::new(tool)
            .args([version, "libavcodec"])
            .stdin(std::process::Stdio::null())
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

fn roots() -> Vec<PathBuf> {
    ROOTS.iter().map(PathBuf::from).collect()
}

/// Whether a new shell finds `brew` by its name. On Apple silicon only once
/// the user did what its installer says last, which is easy to miss: the
/// whole path works either way.
fn shell_finds_brew() -> bool {
    if Path::new("/usr/local/bin/brew").is_file() || Path::new("/etc/paths.d/homebrew").is_file() {
        return true;
    }
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return false;
    };
    [
        ".zprofile",
        ".zshrc",
        ".zshenv",
        ".bash_profile",
        ".profile",
        ".config/fish/config.fish",
    ]
    .iter()
    .filter_map(|name| std::fs::read_to_string(home.join(name)).ok())
    .any(|text| text.contains("/opt/homebrew"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn homebrew_comes_first_then_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let roots = [dir.path().to_owned()];
        let first = Install::new(&roots, true, FORMULA, true);
        assert!(first.homebrew && first.command.contains("Homebrew/install"));
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin/brew"), "").unwrap();
        let then = |found, tools| Install::new(&roots, found, FORMULA, tools).command;
        assert_eq!(then(true, false), "brew install ffmpeg@7");
        assert_eq!(then(true, true), "brew install ffmpeg@7 pkgconf");
        let brew = dir.path().join("bin/brew");
        assert_eq!(
            then(false, false),
            format!("{} install ffmpeg@7", brew.display())
        );
    }

    #[test]
    fn an_engine_that_did_not_start_names_its_ffmpeg() {
        let line = |path: &str| unloaded(&format!("dyld[71]: Library not loaded: {path}"));
        assert_eq!(
            line("/opt/homebrew/opt/ffmpeg@7/lib/libavutil.59.dylib").as_deref(),
            Some("ffmpeg@7")
        );
        assert_eq!(
            line("/usr/local/opt/ffmpeg/lib/libavutil.59.dylib").as_deref(),
            Some("ffmpeg")
        );
        for other in [
            "@rpath/libavutil.59.dylib",
            "/opt/homebrew/opt/libass/lib/libass.9.dylib",
            "/opt/homebrew/opt/ffmpeg@7;rm/lib/x.dylib",
        ] {
            assert_eq!(line(other), None, "{other}");
        }
        assert_eq!(unloaded("a frame was dropped"), None);
    }
}
