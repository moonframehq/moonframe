//! Reads an app's own files before anything opens them: by the exporter as it
//! makes one, and by the player at each launch. Whatever is missing, added or
//! at odds refuses the whole app.

use {
    crate::{
        FORMAT, Info, MAX_SEED, Seed, SeedError,
        layout::{FORBIDDEN_STATE, ICON, INFO, MANIFEST, PROFILE, SEED, TOOLBOX, WINDOW},
        window::{Finding, layout_problems},
    },
    serde::Deserialize,
    std::{
        fs::{self, File},
        io::{self, Read as _},
        path::{Path, PathBuf},
    },
};

/// An app whose files are all there and agree with each other.
#[derive(Clone, Debug)]
pub struct Package {
    pub info: Info,
    /// The values its first launch starts with.
    pub seed: Option<Seed>,
    /// The creator's window.
    pub window: PathBuf,
    /// The player's own shell, style and components.
    pub profile: PathBuf,
    pub icon: PathBuf,
}

/// Why an app cannot open: one sentence to show, and what it is about.
#[derive(Debug, thiserror::Error)]
pub enum ContentError {
    #[error("this app was made for a newer player (format {0}, and this one reads {FORMAT})")]
    Format(u32),
    #[error("this app's {what} is {found}, but it was made as {expected}")]
    Disagrees {
        what: &'static str,
        found: String,
        expected: String,
    },
    #[error("this app holds {0}, which is a link")]
    Link(String),
    #[error("this app holds {0}, which is a program")]
    Program(String),
    #[error("this app holds {0}, which has no place in one")]
    Unexpected(String),
    #[error("this app is missing {0}")]
    Missing(String),
    #[error("this app's {path} is damaged: {why}")]
    Damaged { path: String, why: String },
    #[error("{} cannot be shown by an app: {}", .0, .1.message)]
    Window(String, Finding),
    #[error("this app's first values cannot be used: {0}")]
    Seed(#[from] SeedError),
    #[error("cannot read {path}: {error}")]
    Io { path: String, error: io::Error },
}

impl ContentError {
    /// The file it is about, from the app's resources, and its line if known.
    pub fn location(&self) -> Option<&str> {
        match self {
            Self::Format(_) => Some(INFO),
            Self::Disagrees { .. } => None,
            Self::Link(path)
            | Self::Program(path)
            | Self::Unexpected(path)
            | Self::Missing(path)
            | Self::Window(path, _)
            | Self::Damaged { path, .. }
            | Self::Io { path, .. } => Some(path),
            Self::Seed(_) => Some(SEED),
        }
    }

    pub fn fix(&self) -> Option<&str> {
        match self {
            Self::Window(_, finding) => Some(&finding.fix),
            _ => None,
        }
    }
}

const PLIST: &str = "../Info.plist";
const WINDOW_MAIN: &str = crate::layout::WINDOW_MAIN;
/// What an app always has.
const REQUIRED: &[&str] = &[
    // keep-sorted start
    "app/style.luau",
    "AppIcon.icns",
    "bundle/app/main.luau",
    "bundle/app/style.luau",
    "LICENSE",
    // keep-sorted end
    ICON,
    INFO,
    MANIFEST,
    WINDOW_MAIN,
];
/// The largest file read whole here.
const MAX_TEXT: u64 = 1 << 20;
/// More than any app has, so that a walk ends.
const MAX_FILES: usize = 4096;

/// What programs start with: Mach-O of either byte order and size, and
/// universal; ELF, WebAssembly, a script and Windows' own.
const PROGRAMS: &[&[u8]] = &[
    &[0xfe, 0xed, 0xfa, 0xce],
    &[0xfe, 0xed, 0xfa, 0xcf],
    &[0xce, 0xfa, 0xed, 0xfe],
    &[0xcf, 0xfa, 0xed, 0xfe],
    &[0xca, 0xfe, 0xba, 0xbe],
    &[0xca, 0xfe, 0xba, 0xbf],
    b"\x7fELF",
    b"\0asm",
    b"#!",
    b"MZ",
];

/// Reads and checks the app whose `Contents/Resources` is `resources`, and
/// that the `Info.plist` beside it names the same app.
pub fn validate(resources: &Path) -> Result<Package, ContentError> {
    for required in REQUIRED {
        match resources.join(required).symlink_metadata() {
            Ok(_) => {},
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(ContentError::Missing((*required).to_owned()));
            },
            Err(error) => return Err(io_error(required, error)),
        }
    }
    inventory(resources)?;
    let info = info(resources)?;
    manifest(resources, &info)?;
    plist(resources, &info)?;
    let main = text(resources, WINDOW_MAIN)?;
    if let Some(finding) = layout_problems(&main).into_iter().next() {
        let at = format!("{WINDOW_MAIN}:{}", finding.line);
        return Err(ContentError::Window(at, finding));
    }
    let seed = match read(resources, SEED, MAX_SEED as u64 + 1) {
        Ok(bytes) => Some(Seed::parse(&bytes)?),
        Err(ContentError::Missing(_)) => None,
        Err(error) => return Err(error),
    };
    Ok(Package {
        info,
        seed,
        window: resources.join(WINDOW),
        profile: resources.join(PROFILE),
        icon: resources.join(ICON),
    })
}

/// Whether the file `path` has a place in an app. Nothing under a folder of
/// mods or providers does.
fn expected(path: &str) -> bool {
    if REQUIRED.contains(&path) || path == SEED {
        return true;
    }
    let component = |root: &str| {
        path.strip_prefix(root)
            .and_then(|rest| rest.strip_prefix("/components/"))
            .and_then(|name| name.strip_suffix(".luau"))
            .is_some_and(|name| !name.is_empty() && !name.contains('/'))
    };
    path.strip_prefix(WINDOW) == Some("/style.luau")
        || [TOOLBOX, PROFILE, WINDOW].into_iter().any(component)
}

/// Walks every file: each where one belongs, and none a link or a program.
fn inventory(resources: &Path) -> Result<(), ContentError> {
    let mut folders = vec![String::new()];
    let mut left = MAX_FILES;
    while let Some(folder) = folders.pop() {
        let listed = fs::read_dir(resources.join(&folder));
        for entry in listed.map_err(|error| io_error(&folder, error))? {
            let entry = entry.map_err(|error| io_error(&folder, error))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if folder.is_empty() {
                name
            } else {
                format!("{folder}/{name}")
            };
            left = left
                .checked_sub(1)
                .ok_or_else(|| ContentError::Unexpected(path.clone()))?;
            // Of the entry itself: a link is not followed.
            let about = entry.metadata().map_err(|error| io_error(&path, error))?;
            if about.is_symlink() {
                return Err(ContentError::Link(path));
            }
            if path == FORBIDDEN_STATE {
                return Err(ContentError::Unexpected(path));
            }
            if about.is_dir() {
                folders.push(path);
                continue;
            }
            if !about.is_file() || !expected(&path) {
                return Err(ContentError::Unexpected(path));
            }
            if runs(&about) || PROGRAMS.iter().any(|magic| starts(&entry.path(), magic)) {
                return Err(ContentError::Program(path));
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn runs(about: &fs::Metadata) -> bool {
    std::os::unix::fs::MetadataExt::mode(about) & 0o111 != 0
}

#[cfg(not(unix))]
fn runs(_: &fs::Metadata) -> bool {
    false
}

fn starts(path: &Path, magic: &[u8]) -> bool {
    let mut found = vec![0; magic.len()];
    File::open(path).is_ok_and(|mut file| file.read_exact(&mut found).is_ok()) && found == magic
}

fn info(resources: &Path) -> Result<Info, ContentError> {
    /// Read first: a later format may hold fields unknown here.
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    let bytes = read(resources, INFO, MAX_TEXT)?;
    let damaged = |error: serde_json::Error| damaged(INFO, error);
    let Format { format } = serde_json::from_slice(&bytes).map_err(damaged)?;
    if format != FORMAT {
        return Err(ContentError::Format(format));
    }
    serde_json::from_slice(&bytes).map_err(damaged)
}

/// The packaged profile says the same as `info`, and asks for nothing else.
fn manifest(resources: &Path, info: &Info) -> Result<(), ContentError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Manifest {
        app: App,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct App {
        name: String,
        title: String,
        version: String,
        icon: String,
        single_instance: bool,
    }
    let Manifest { app } = toml::from_str(&text(resources, MANIFEST)?)
        .map_err(|error| damaged(MANIFEST, error.message()))?;
    if app.icon != "icon.png" || !app.single_instance {
        return Err(damaged(MANIFEST, "it does not run as an exported app"));
    }
    agree("profile", app.name, &info.identity.profile())?;
    agree("title", app.title, &info.title)?;
    agree("version", app.version, &info.version)
}

fn plist(resources: &Path, info: &Info) -> Result<(), ContentError> {
    let text = text(resources, PLIST)?;
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 1024,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(&text, options)
        .map_err(|error| damaged(PLIST, error))?;
    let value = |key: &str| {
        document
            .descendants()
            .find(|node| node.has_tag_name("key") && node.text() == Some(key))
            .and_then(|node| node.next_sibling_element())
            .filter(|node| node.has_tag_name("string"))
            .and_then(|node| node.text())
            .unwrap_or_default()
            .to_owned()
    };
    let build = info.build.to_string();
    for (what, key, expected) in [
        (
            "bundle identifier",
            "CFBundleIdentifier",
            info.identity.bundle_id().as_str(),
        ),
        ("name", "CFBundleName", info.title.as_str()),
        ("version", "CFBundleShortVersionString", &info.version),
        ("build", "CFBundleVersion", &build),
    ] {
        agree(what, value(key), expected)?;
    }
    Ok(())
}

fn agree(what: &'static str, found: String, expected: &str) -> Result<(), ContentError> {
    if found == expected {
        return Ok(());
    }
    Err(ContentError::Disagrees {
        what,
        found: format!("`{found}`"),
        expected: format!("`{expected}`"),
    })
}

fn text(resources: &Path, path: &str) -> Result<String, ContentError> {
    String::from_utf8(read(resources, path, MAX_TEXT)?).map_err(|error| damaged(path, error))
}

/// The file `path`, at most `limit` bytes of it or an error.
fn read(resources: &Path, path: &str, limit: u64) -> Result<Vec<u8>, ContentError> {
    let mut bytes = Vec::new();
    let read = File::open(resources.join(path))
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes));
    match read {
        Ok(size) if size as u64 > limit => Err(damaged(path, "it is too large")),
        Ok(_) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(ContentError::Missing(path.to_owned()))
        },
        Err(error) => Err(io_error(path, error)),
    }
}

fn damaged(path: &str, why: impl ToString) -> ContentError {
    ContentError::Damaged {
        path: path.to_owned(),
        why: why.to_string(),
    }
}

fn io_error(path: &str, error: io::Error) -> ContentError {
    ContentError::Io {
        path: path.to_owned(),
        error,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
