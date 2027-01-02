//! Launchers: a mod of the app in the system's list of apps, with a name and
//! an icon of its own (`app:launcher`). Each only opens a link to the app,
//! `<scheme>://window/<mod>`, so it holds no code and no state.
//!
//! On Linux it is a `.desktop` file in `$XDG_DATA_HOME/applications`; the
//! window it opens has the file's name as its app id, which is how desktops
//! give it the icon. On macOS it is a small `.app` in `~/Applications`, whose
//! script opens the link. What is installed is noted in the app's state
//! folder, with the icons.

use {
    crate::{
        bundle,
        paths::{self, Folders},
        relaunch,
    },
    serde::{Deserialize, Serialize},
    std::{
        fs, io,
        path::{Path, PathBuf},
        process::Command,
    },
};

/// The icon a launcher shows, as it was asked for, to change it later.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Shown {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `#rrggbb`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// The window a launcher opens: a copy of a mod, as the shell mounts it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Window {
    #[serde(rename = "mod")]
    pub of: String,
    pub id: String,
    /// What the copy is drawn with, as JSON.
    #[serde(default)]
    pub props: serde_json::Value,
    #[serde(default)]
    pub size: Option<(f32, f32)>,
}

/// One that is installed.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Installed {
    #[serde(flatten)]
    pub window: Window,
    pub name: String,
    #[serde(flatten)]
    pub shown: Shown,
    /// The `.desktop` file or `.app`.
    path: PathBuf,
}

/// Where an app's launchers are, and what they run.
#[derive(Clone, Debug)]
pub struct Launchers {
    /// The app's id for the window system (`Folders::app_id`).
    app_id: String,
    scheme: String,
    /// The app's executable, with the arguments that make it this app.
    program: Vec<String>,
    /// Notes and icons.
    kept: PathBuf,
    /// Where the system looks for them.
    place: PathBuf,
}

/// The app id of the window a launcher for the mod `of` opens.
pub fn window_app_id(app_id: &str, of: &str) -> String {
    format!("{app_id}.{of}")
}

impl Launchers {
    /// Those of the app running now from `folders`. Err says why there can be
    /// none.
    pub fn here(folders: &Folders) -> Result<Self, String> {
        if folders.user.is_none() {
            return Err("a run without the user's folder installs nothing".to_owned());
        }
        let scheme = folders
            .schemes()
            .into_iter()
            .next()
            .ok_or("this app opens no links, which launchers need")?;
        let place = if cfg!(target_os = "macos") {
            std::env::home_dir().map(|home| home.join("Applications"))
        } else if cfg!(target_os = "linux") {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|folder| folder.is_absolute())
                .or_else(|| Some(std::env::home_dir()?.join(".local/share")))
                .map(|data| data.join("applications"))
        } else {
            return Err("apps can be installed on macOS and Linux only".to_owned());
        };
        let exe = std::env::current_exe().map_err(text)?;
        let program = std::iter::once(exe.into_os_string())
            .chain(relaunch::launch_args())
            .map(|word| word.into_string().map_err(|_| "its path is not text"))
            .collect::<Result<_, _>>()?;
        let folder = match &folders.profile {
            Some(profile) => format!("launchers-{profile}"),
            None => "launchers".to_owned(),
        };
        Ok(Self {
            app_id: folders.app_id(),
            scheme,
            program,
            kept: paths::state_dir().join(folder),
            place: place.ok_or("there is no home folder to install it in")?,
        })
    }

    /// Those still where they were put, by name.
    pub fn list(&self) -> Vec<Installed> {
        let mut list: Vec<Installed> = fs::read_dir(&self.kept)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                self.installed(name.strip_suffix(".json")?)
            })
            .collect();
        list.sort_by(|a, b| (&a.name, &a.window.of).cmp(&(&b.name, &b.window.of)));
        list
    }

    /// The launcher of the mod `of`, if there is one.
    pub fn installed(&self, of: &str) -> Option<Installed> {
        if !moonframe_core::entries::module_name(of) {
            return None;
        }
        let note = fs::read(self.note(of)).ok()?;
        let installed: Installed = serde_json::from_slice(&note).ok()?;
        (installed.window.of == of && installed.path.exists()).then_some(installed)
    }

    /// Installs one called `name` that opens `window`, with the icon `png`,
    /// or changes the one there is.
    pub fn install(
        &self,
        window: Window,
        name: &str,
        shown: Shown,
        png: &[u8],
    ) -> Result<(), String> {
        let of = window.of.as_str();
        if !moonframe_core::entries::module_name(of) {
            return Err(format!("`{of}` is not a mod's name"));
        }
        fs::create_dir_all(&self.kept).map_err(text)?;
        fs::create_dir_all(&self.place).map_err(text)?;
        let before = self.installed(of);
        let icon = self.kept.join(format!("{of}.png"));
        write(&icon, png)?;
        let path = if cfg!(target_os = "macos") {
            self.bundle(of, name, png, before.as_ref())?
        } else {
            let id = window_app_id(&self.app_id, of);
            let path = self.place.join(format!("{id}.desktop"));
            write(&path, self.desktop_entry(of, name, &icon)?.as_bytes())?;
            path
        };
        if let Some(before) = before.filter(|before| before.path != path) {
            remove(&before.path)?;
        }
        let installed = Installed {
            name: name.to_owned(),
            shown,
            path,
            window,
        };
        let note = serde_json::to_vec(&installed).map_err(|error| error.to_string())?;
        write(&self.note(&installed.window.of), &note)
    }

    /// Writes the `.desktop` files again that run another program than this
    /// one: the app moved, as an update may do.
    pub fn refresh(&self) -> Result<(), String> {
        if !cfg!(target_os = "linux") {
            return Ok(());
        }
        for Installed {
            window, name, path, ..
        } in self.list()
        {
            let icon = self.kept.join(format!("{}.png", window.of));
            let entry = self.desktop_entry(&window.of, &name, &icon)?;
            if fs::read_to_string(&path).is_ok_and(|there| there != entry) {
                write(&path, entry.as_bytes())?;
            }
        }
        Ok(())
    }

    /// Takes the launcher of the mod `of` away; one that is gone already is
    /// no problem.
    pub fn remove(&self, of: &str) -> Result<(), String> {
        if !moonframe_core::entries::module_name(of) {
            return Err(format!("`{of}` is not a mod's name"));
        }
        if let Some(installed) = self.installed(of) {
            remove(&installed.path)?;
        }
        remove(&self.kept.join(format!("{of}.png")))?;
        remove(&self.note(of))
    }

    fn note(&self, of: &str) -> PathBuf {
        self.kept.join(format!("{of}.json"))
    }

    fn link(&self, of: &str) -> String {
        format!("{}://window/{of}", self.scheme)
    }

    fn desktop_entry(&self, of: &str, name: &str, icon: &Path) -> Result<String, String> {
        let icon = icon.to_str().ok_or("its icon's path is not text")?;
        let exec: Vec<String> = self
            .program
            .iter()
            .chain([&self.link(of)])
            .map(|word| exec_word(word))
            .collect();
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec={}\nIcon={}\n\
             StartupWMClass={}\nTerminal=false\n",
            value(name),
            exec.join(" "),
            value(icon),
            window_app_id(&self.app_id, of),
        );
        Ok(text)
    }

    /// Writes `<name>.app`, over the one this mod had only.
    fn bundle(
        &self,
        of: &str,
        name: &str,
        png: &[u8],
        before: Option<&Installed>,
    ) -> Result<PathBuf, String> {
        // What a file's name can't hold on macOS, or would hide it.
        let file = name.replace(['/', ':'], "-");
        let path = self
            .place
            .join(format!("{}.app", file.trim_start_matches('.')));
        if path.symlink_metadata().is_ok() && before.is_none_or(|before| before.path != path) {
            return Err(format!(
                "there is an app called “{name}” in {} already: pick another name",
                self.place.display()
            ));
        }
        // Made whole beside it, so a failure leaves the one there is.
        let made = tempfile::Builder::new()
            .prefix(".launcher-")
            .tempdir_in(&self.place)
            .map_err(text)?;
        let app = made.path().join("made.app");
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("MacOS")).map_err(text)?;
        fs::create_dir_all(contents.join("Resources")).map_err(text)?;
        bundle::icns(png, &contents.join("Resources/AppIcon.icns"))?;
        write(
            &contents.join("Info.plist"),
            self.plist(of, name).as_bytes(),
        )?;
        let script = contents.join("MacOS/open");
        write(&script, self.script(of).as_bytes())?;
        executable(&script)?;
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app)
            .output();
        if !signed.is_ok_and(|output| output.status.success()) {
            tracing::warn!("cannot sign the launcher {}", path.display());
        }
        remove(&path)?;
        fs::rename(&app, &path).map_err(text)?;
        Ok(path)
    }

    /// It opens the link and leaves, so it shows nothing of its own in the
    /// Dock (`LSUIElement`).
    fn plist(&self, of: &str, name: &str) -> String {
        let (name, id) = (
            bundle::escape(name),
            bundle::escape(&window_app_id(&self.app_id, of)),
        );
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>{name}</string>
    <key>CFBundleDisplayName</key><string>{name}</string>
    <key>CFBundleIdentifier</key><string>{id}</string>
    <key>CFBundleExecutable</key><string>open</string>
    <key>CFBundleIconFile</key><string>AppIcon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>LSUIElement</key><true/>
</dict>
</plist>
"#
        )
    }

    fn script(&self, of: &str) -> String {
        let app = self
            .program
            .first()
            .and_then(|exe| relaunch::bundle(Path::new(exe)));
        self.script_for(app.as_deref().and_then(Path::to_str), of)
    }

    /// A bundled app is opened as the Finder would, and brought forward if it
    /// runs. One that takes arguments to be this app (`--profile`) is started
    /// again with them, as one run from its executable is, and hands over:
    /// the bundle that runs already may be another app.
    fn script_for(&self, bundle: Option<&str>, of: &str) -> String {
        let link = self.link(of);
        let arguments = self.program.get(1..).unwrap_or_default();
        let before: &[&str] = match bundle {
            Some(app) if arguments.is_empty() => &["/usr/bin/open", "-a", app],
            Some(app) => &["/usr/bin/open", "-n", "-a", app, "--args"],
            None => &[self.program.first().map_or("", String::as_str)],
        };
        let words: Vec<String> = (before.iter().copied())
            .chain(arguments.iter().map(String::as_str))
            .chain([link.as_str()])
            .map(shell_word)
            .collect();
        format!("#!/bin/sh\nexec {}\n", words.join(" "))
    }
}

/// `text` as the value of a key in a `.desktop` file.
fn value(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

/// `word` as one argument of a `.desktop` file's `Exec`: quoted, then escaped
/// as any value, with no field code (`%u`) read in it.
fn exec_word(word: &str) -> String {
    let mut quoted = String::from("\"");
    for letter in word.chars() {
        match letter {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', letter]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted.push('"');
    value(&quoted)
}

/// `word` as one argument of a shell's command.
fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Where icons drawn for an app that is no launcher wait to be used.
fn drawn() -> PathBuf {
    paths::cache().join("app-icons")
}

/// Keeps `png`, drawn for an app to export, by what it holds.
pub fn keep_icon(png: &[u8]) -> Result<PathBuf, String> {
    use {
        sha2::{Digest as _, Sha256},
        std::fmt::Write as _,
    };
    let mut name = String::new();
    for byte in Sha256::digest(png).iter().take(16) {
        let _ = write!(name, "{byte:02x}");
    }
    fs::create_dir_all(drawn()).map_err(text)?;
    let path = drawn().join(format!("{name}.png"));
    write(&path, png)?;
    Ok(path)
}

/// The icon at `path`, which must be one [`keep_icon`] kept.
pub fn kept_icon(path: &Path) -> Result<Vec<u8>, String> {
    let ours = path.parent() == Some(&drawn())
        && path.symlink_metadata().is_ok_and(|found| found.is_file());
    if !ours {
        return Err("Choose the icon again.".to_owned());
    }
    fs::read(path).map_err(text)
}

fn text(error: io::Error) -> String {
    error.to_string()
}

/// Writes the whole file or leaves the one there.
fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use io::Write as _;
    let folder = path.parent().ok_or("a file with no folder")?;
    let written = tempfile::NamedTempFile::new_in(folder).and_then(|mut file| {
        file.write_all(bytes)?;
        readable(file.path())?;
        file.persist(path).map(drop).map_err(|error| error.error)
    });
    written.map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// As any file a program makes: a temporary one is the user's alone, and some
/// desktops read these from another account's process.
#[cfg(unix)]
fn readable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn readable(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(text)
}

#[cfg(not(unix))]
fn executable(_: &Path) -> Result<(), String> {
    Ok(())
}

fn remove(path: &Path) -> Result<(), String> {
    let removed = match path.symlink_metadata() {
        Ok(there) if there.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {error}", path.display()))
        },
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn launchers(folder: &Path) -> Launchers {
        Launchers {
            app_id: "dev.example.simple".to_owned(),
            scheme: "simple".to_owned(),
            program: ["/opt/my apps/simple", "--profile", "a$b"]
                .map(str::to_owned)
                .to_vec(),
            kept: folder.join("state"),
            place: folder.join("applications"),
        }
    }

    fn window() -> Window {
        Window {
            of: "saved-3".to_owned(),
            id: "shown".to_owned(),
            props: serde_json::json!({ "alone": true }),
            size: Some((900., 640.)),
        }
    }

    fn orange() -> Shown {
        Shown {
            icon: Some("activity".to_owned()),
            color: Some("#ea580c".to_owned()),
        }
    }

    #[test]
    fn an_entry_runs_the_app_with_the_link_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let entry = launchers(dir.path())
            .desktop_entry("saved-3", "50% \\ Runs", Path::new("/state/saved-3.png"))
            .unwrap();
        let lines: Vec<&str> = entry.lines().collect();
        assert_eq!(lines, [
            "[Desktop Entry]",
            "Type=Application",
            r"Name=50% \\ Runs",
            r#"Exec="/opt/my apps/simple" "--profile" "a\\$b" "simple://window/saved-3""#,
            "Icon=/state/saved-3.png",
            "StartupWMClass=dev.example.simple.saved-3",
            "Terminal=false",
        ]);
    }

    #[test]
    fn a_word_holds_no_field_code_and_ends_no_line() {
        assert_eq!(exec_word("a%u"), r#""a%%u""#);
        assert_eq!(exec_word("a\nExec=rm"), r#""a\nExec=rm""#);
        assert_eq!(shell_word("it's; rm"), r"'it'\''s; rm'");
    }

    #[test]
    fn a_script_runs_the_app_with_the_link() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            launchers(dir.path()).script("saved-3"),
            "#!/bin/sh\nexec '/opt/my apps/simple' '--profile' 'a$b' 'simple://window/saved-3'\n"
        );
    }

    #[test]
    fn a_bundled_app_is_opened_with_the_arguments_that_make_it_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let mut launchers = launchers(dir.path());
        let bundle = Some("/Applications/Moonframe.app");
        assert_eq!(
            launchers.script_for(bundle, "saved-3"),
            "#!/bin/sh\nexec '/usr/bin/open' '-n' '-a' '/Applications/Moonframe.app' '--args' \
             '--profile' 'a$b' 'simple://window/saved-3'\n"
        );
        launchers.program.truncate(1);
        assert_eq!(
            launchers.script_for(bundle, "saved-3"),
            "#!/bin/sh\nexec '/usr/bin/open' '-a' '/Applications/Moonframe.app' \
             'simple://window/saved-3'\n"
        );
    }

    #[test]
    fn one_is_installed_changed_and_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let launchers = launchers(dir.path());
        assert!(launchers.list().is_empty());
        // `sips` reads a real picture only.
        let png = include_bytes!("../../../assets/icon.png");
        launchers.install(window(), "Runs", orange(), png).unwrap();
        launchers
            .install(window(), "Race training", orange(), png)
            .unwrap();
        let list = launchers.list();
        assert_eq!(list.len(), 1, "changed, not added");
        assert_eq!(list[0].name, "Race training");
        assert_eq!(list[0].shown, orange());
        assert_eq!(list[0].window, window());
        assert_eq!(launchers.installed("saved-3"), list.first().cloned());
        assert!(launchers.installed("../saved-3").is_none());
        assert_eq!(fs::read_dir(&launchers.place).unwrap().count(), 1);
        launchers.remove("saved-3").unwrap();
        assert!(launchers.list().is_empty());
        assert_eq!(fs::read_dir(&launchers.place).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&launchers.kept).unwrap().count(), 0);
        launchers.remove("saved-3").unwrap();
    }

    #[test]
    fn nothing_outside_its_folder_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let launchers = launchers(dir.path());
        fs::create_dir_all(&launchers.kept).unwrap();
        let other = launchers.kept.join("../notes.json");
        fs::write(&other, "{}").unwrap();
        assert!(launchers.remove("../notes").is_err());
        assert!(other.exists());
    }

    #[test]
    fn one_the_user_deleted_is_not_listed() {
        let dir = tempfile::tempdir().unwrap();
        let launchers = launchers(dir.path());
        let png = include_bytes!("../../../assets/icon.png");
        launchers.install(window(), "Runs", orange(), png).unwrap();
        remove(&launchers.list()[0].path).unwrap();
        assert!(launchers.list().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn an_app_that_moved_is_run_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let mut launchers = launchers(dir.path());
        launchers
            .install(window(), "Runs", orange(), b"png")
            .unwrap();
        launchers.program = vec!["/opt/2/simple".to_owned()];
        launchers.refresh().unwrap();
        let entry = fs::read_to_string(&launchers.list()[0].path).unwrap();
        assert!(
            entry.contains(r#"Exec="/opt/2/simple" "simple://window/saved-3""#),
            "{entry}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_app_of_that_name_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let launchers = launchers(dir.path());
        fs::create_dir_all(launchers.place.join("Runs.app")).unwrap();
        let png = include_bytes!("../../../assets/icon.png");
        let refused = launchers.install(window(), "Runs", orange(), png);
        assert!(refused.unwrap_err().contains("already"));
        assert!(launchers.place.join("Runs.app").is_dir());
    }
}
