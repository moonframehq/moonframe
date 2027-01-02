//! Puts an app together: the kit's player and components, the window, its
//! first values, and who it is.

use {
    crate::{
        Cancel, Digest, Error, Kit, at,
        digest::Parts,
        kit::PLAYER,
        scan::{Files, read, scan_files},
    },
    moonframe_packages::packages::valid_title,
    moonframe_player_kit::{
        FORMAT, Identity, Info, Seed,
        layout::{ICON, INFO, MANIFEST, SEED, WINDOW},
        validate,
    },
    std::{
        fs::{self, File},
        io::Write as _,
        path::{Path, PathBuf},
        sync::Arc,
    },
    tempfile::TempDir,
};

/// What a new app opens with.
#[derive(Clone, Debug, PartialEq)]
pub enum Values {
    /// What the window's source starts with.
    BuiltIn,
    /// What its creator had saved.
    Saved(Seed),
}

/// The app to make.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    pub identity: Identity,
    pub title: &'a str,
    /// `1.2.0`, as About shows it.
    pub version: &'a str,
    pub build: u64,
    pub icon_png: &'a [u8],
    /// The folder of the window, which is only read.
    pub window: &'a Path,
    pub values: Values,
}

/// A whole app in a private folder, signed ad hoc. Gone once dropped, and once
/// no preview runs from it.
#[derive(Debug)]
pub struct Staged {
    pub(crate) folder: Arc<TempDir>,
    title: String,
    digest: Digest,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const CODESIGN: &str = "/usr/bin/codesign";
/// Beside the app, so that the disk image holds nothing else.
const VOLUME: &str = "volume";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Whether an app can have this title, and if not why, for beside its field.
pub fn check_title(title: &str) -> Result<(), String> {
    if valid_title(title.trim()) {
        return Ok(());
    }
    Err("Use up to 64 characters, without / \\ : < > & or a dot at the start.".to_owned())
}

/// Makes the app `request` describes, in a new folder in `dir`.
pub fn stage(
    kit: &Kit,
    request: &Request<'_>,
    dir: &Path,
    cancel: &Cancel,
) -> Result<Staged, Error> {
    let staged = assemble(kit, request, dir, cancel)?;
    finish(&staged, request.icon_png, cancel)?;
    validate(&staged.contents().join("Resources"))?;
    Ok(staged)
}

/// All of the app but what only a Mac makes: its icon and its signature.
pub(crate) fn assemble(
    kit: &Kit,
    request: &Request<'_>,
    dir: &Path,
    cancel: &Cancel,
) -> Result<Staged, Error> {
    let title = request.title.trim();
    check_title(title).map_err(Error::Title)?;
    if !request.icon_png.starts_with(PNG) {
        return Err(Error::Icon);
    }
    let files = read(request.window).map_err(|problem| Error::Window(vec![problem]))?;
    let problems = scan_files(&files, kit);
    if !problems.is_empty() {
        return Err(Error::Window(problems));
    }
    cancel.check()?;
    fs::create_dir_all(dir).map_err(at(dir))?;
    let folder = tempfile::Builder::new()
        .prefix("export-")
        .tempdir_in(dir)
        .map_err(at(dir))?;
    let staged = Staged {
        folder: Arc::new(folder),
        title: title.to_owned(),
        digest: digest(kit, title, request, &files),
    };
    let resources = staged.contents().join("Resources");
    for name in kit.files() {
        // Written for this app below.
        if name == MANIFEST {
            continue;
        }
        let (path, program) = if name == PLAYER {
            (staged.executable(), true)
        } else {
            (resources.join(name), false)
        };
        let mut file = create(&path, program)?;
        kit.copy(name, &mut file, cancel)?;
    }
    for (name, text) in &files {
        write(&resources.join(WINDOW).join(name), text.as_bytes())?;
    }
    if let Values::Saved(seed) = &request.values {
        write(&resources.join(SEED), &json(seed.parts())?)?;
    }
    let info = Info {
        format: FORMAT,
        identity: request.identity,
        title: title.to_owned(),
        version: request.version.to_owned(),
        build: request.build,
        player: kit.player().to_owned(),
    };
    write(&resources.join(INFO), &json(&info)?)?;
    write(&resources.join(MANIFEST), manifest(&info).as_bytes())?;
    // The manifest's own rules, its version's included.
    let profile = resources.join(MANIFEST);
    moonframe_packages::packages::App::read(profile.parent().unwrap_or(&profile))
        .map_err(Error::Title)?;
    write(&resources.join(ICON), request.icon_png)?;
    write(
        &staged.contents().join("Info.plist"),
        plist(&info).as_bytes(),
    )?;
    Ok(staged)
}

impl Staged {
    /// What the app is made of: the kit, title, version, icon, window and first
    /// values. Not its identity or build, which an export gets only once its
    /// preview was approved.
    pub fn digest(&self) -> Digest {
        self.digest
    }

    /// `Title.app`.
    pub fn app(&self) -> PathBuf {
        self.volume().join(format!("{}.app", self.title))
    }

    /// What the disk image shows.
    pub(crate) fn volume(&self) -> PathBuf {
        self.folder.path().join(VOLUME)
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) fn executable(&self) -> PathBuf {
        self.contents().join("MacOS").join(PLAYER)
    }

    pub(crate) fn contents(&self) -> PathBuf {
        self.app().join("Contents")
    }
}

fn digest(kit: &Kit, title: &str, request: &Request<'_>, files: &Files) -> Digest {
    let mut parts = Parts::default();
    parts.add(kit.digest.to_string().as_bytes());
    parts.add(title.as_bytes());
    parts.add(request.version.as_bytes());
    parts.add(request.icon_png);
    if let Values::Saved(seed) = &request.values {
        parts.add(b"saved");
        for (key, value) in seed.parts() {
            parts.add(key.as_bytes());
            parts.add(value.to_string().as_bytes());
        }
    }
    parts.add(b"window");
    for (name, text) in files {
        parts.add(name.as_bytes());
        parts.add(text.as_bytes());
    }
    parts.digest()
}

#[cfg(target_os = "macos")]
fn finish(staged: &Staged, icon: &[u8], cancel: &Cancel) -> Result<(), Error> {
    let path = staged.contents().join("Resources/AppIcon.icns");
    moonframe_packages::bundle::icns(icon, &path).map_err(|said| Error::Tool {
        tool: "making the icon".to_owned(),
        said,
    })?;
    cancel.tool(
        std::process::Command::new(CODESIGN)
            .args(["--force", "--sign", "-"])
            .arg(staged.app()),
    )
}

#[cfg(not(target_os = "macos"))]
fn finish(_: &Staged, _: &[u8], _: &Cancel) -> Result<(), Error> {
    Err(Error::Tool {
        tool: CODESIGN.to_owned(),
        said: "Mac apps are made on a Mac".to_owned(),
    })
}

/// Readable by everyone: the app may be installed for all users of a Mac.
fn create(path: &Path, program: bool) -> Result<File, Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(at(parent))?;
    }
    let file = File::create_new(path).map_err(at(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if program {
            0o755
        } else {
            0o644
        };
        let mode = fs::Permissions::from_mode(mode);
        file.set_permissions(mode).map_err(at(path))?;
    }
    #[cfg(not(unix))]
    let _ = program;
    Ok(file)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    create(path, false)?.write_all(bytes).map_err(at(path))
}

fn json(value: &impl serde::Serialize) -> Result<Vec<u8>, Error> {
    serde_json::to_vec(value).map_err(|error| at(Path::new("the app\u{2019}s data"))(error.into()))
}

/// The whole of it: the kit's has hints for the build, and no identity.
fn manifest(info: &Info) -> String {
    // A JSON string is a TOML one.
    let text = |text: &str| serde_json::Value::from(text).to_string();
    format!(
        "[app]\nname = {}\ntitle = {}\nversion = {}\nicon = \"icon.png\"\nsingle_instance = true\n",
        text(&info.identity.profile()),
        text(&info.title),
        text(&info.version),
    )
}

/// Its title and version need no escapes: the manifest's rules keep out what
/// would.
fn plist(info: &Info) -> String {
    let Info {
        identity,
        title,
        version,
        build,
        ..
    } = info;
    let id = identity.bundle_id();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>{title}</string>
    <key>CFBundleDisplayName</key><string>{title}</string>
    <key>CFBundleIdentifier</key><string>{id}</string>
    <key>CFBundleExecutable</key><string>{PLAYER}</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{build}</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    )
}
