//! Linux: desktop entries, icon themes, `/proc`, and the X11 clipboard, which
//! Wayland desktops keep in step with theirs.

#[path = "linux/clipboard.rs"]
mod clipboard;
#[path = "linux/entry.rs"]
mod entry;
#[path = "linux/icons.rs"]
mod icons;
#[path = "linux/login.rs"]
pub(crate) mod login;

use {
    crate::{
        apps::{Application, Found},
        system::start,
        tools::on_path,
    },
    entry::Entry,
    std::{
        collections::{HashMap, HashSet},
        fs,
        os::unix::process::CommandExt as _,
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::UNIX_EPOCH,
    },
};
pub(crate) use {
    clipboard::{Board, copy},
    icons::icon,
};

/// How far down an applications folder entries are looked for.
const DEEP: usize = 3;
/// Programs that run others: one running says nothing of which app does.
const RUNNERS: [&str; 9] = [
    "bash", "electron", "env", "flatpak", "java", "node", "python3", "sh", "snap",
];

/// The folders with data for apps, the user's own first.
fn data() -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let own = std::env::var_os("XDG_DATA_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".local/share"), PathBuf::from);
    let shared = std::env::var_os("XDG_DATA_DIRS")
        .filter(|folders| !folders.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut all = vec![own.clone()];
    all.extend(std::env::split_paths(&shared));
    // Added to the list by the session, which one started otherwise misses.
    all.push(own.join("flatpak/exports/share"));
    all.extend(["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from));
    let mut seen = HashSet::new();
    all.retain(|folder| folder.is_absolute() && seen.insert(folder.clone()));
    all
}

pub(crate) fn folders() -> Vec<PathBuf> {
    data()
        .into_iter()
        .map(|folder| folder.join("applications"))
        .collect()
}

pub(crate) fn apps(_: &HashMap<String, Found>) -> Option<Vec<Found>> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    find(&folders(), &entry::languages(), &desktop)
}

/// The apps in `folders`: an entry in an earlier one stands for those of its
/// name in later ones, to change or hide them.
fn find(folders: &[PathBuf], languages: &[String], desktop: &str) -> Option<Vec<Found>> {
    let (mut seen, mut all, mut read) = (HashSet::new(), Vec::new(), false);
    for folder in folders {
        let mut files = Vec::new();
        read |= list(folder, DEEP, &mut files);
        for file in files {
            let Ok(name) = file.strip_prefix(folder) else {
                continue;
            };
            // `kde/okular.desktop` is `kde-okular.desktop`.
            if seen.insert(name.to_string_lossy().replace('/', "-")) {
                all.extend(found(&file, languages, desktop));
            }
        }
    }
    read.then_some(all)
}

fn list(folder: &Path, deep: usize, all: &mut Vec<PathBuf>) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_some_and(|kind| kind == "desktop") {
            all.push(path);
        } else if deep > 1 && path.is_dir() {
            list(&path, deep - 1, all);
        }
    }
    true
}

fn found(file: &Path, languages: &[String], desktop: &str) -> Option<Found> {
    let entry = Entry::read(file)?;
    if !entry.shows(desktop) {
        return None;
    }
    let words = entry.command(file)?;
    let program = program(&words)?;
    let name = entry.text("Name", languages)?;
    let mut other: Vec<String> = [entry.get("Name"), entry.text("GenericName", languages)]
        .into_iter()
        .flatten()
        .chain(entry.list("Keywords", languages))
        // `code` for Visual Studio Code: what one would type in a terminal.
        .chain(
            program
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !RUNNERS.contains(name))
                .map(str::to_owned),
        )
        .collect();
    other.retain(|word| *word != name && !word.trim().is_empty());
    let changed = fs::metadata(file).and_then(|file| file.modified()).ok()?;
    Some(Found {
        id: file.to_str()?.to_owned(),
        name,
        words: other,
        program: program.to_string_lossy().into_owned(),
        picture: entry.get("Icon").unwrap_or_default(),
        changed: changed
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64),
    })
}

/// The program `words` start, past an `env` that sets variables for it:
/// `None` when it is not here, as for an app since removed.
fn program(words: &[String]) -> Option<PathBuf> {
    let mut words = words.iter();
    let mut first = words.next()?;
    if Path::new(first).file_name()? == "env" {
        first = words.find(|word| !word.contains('=') && !word.starts_with('-'))?;
    }
    if first.starts_with('/') {
        let program = PathBuf::from(first);
        return program.is_file().then_some(program);
    }
    on_path(first)
}

pub(crate) fn open(app: &Found) {
    let file = Path::new(&app.id);
    // Read again: it says where to start, and in what.
    let entry = Entry::read(file);
    let Some((entry, words)) = entry.and_then(|entry| {
        let words = entry.command(file)?;
        Some((entry, words))
    }) else {
        tracing::warn!("cannot open {}: its entry is gone", app.id);
        return;
    };
    let mut words = words.into_iter();
    let Some(mut command) = words.next().map(Command::new) else {
        return;
    };
    command.args(words);
    if entry.is("Terminal") {
        let Some((terminal, flag)) = terminal() else {
            tracing::warn!("cannot open {}: no terminal to open it in", app.id);
            return;
        };
        let mut inside = Command::new(terminal);
        inside.args(flag).arg(command.get_program());
        inside.args(command.get_args());
        command = inside;
    }
    if let Some(folder) = entry
        .get("Path")
        .filter(|folder| Path::new(folder).is_dir())
    {
        command.current_dir(folder);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Not one with Mooncast: a Ctrl-C in its terminal is not for the app.
        .process_group(0);
    start(command);
}

/// A terminal and what comes before the command to run in it.
fn terminal() -> Option<(PathBuf, Option<&'static str>)> {
    [
        ("xdg-terminal-exec", None),
        ("x-terminal-emulator", Some("-e")),
        ("gnome-terminal", Some("--")),
        ("konsole", Some("-e")),
        ("kitty", None),
        ("alacritty", Some("-e")),
        ("foot", None),
        ("xterm", Some("-e")),
    ]
    .into_iter()
    .find_map(|(name, flag)| Some((on_path(name)?, flag)))
}

/// Those whose program runs, or whose id a process' control group names, as
/// GNOME and KDE have it for what they start.
pub(crate) fn running(apps: &[Application]) -> HashSet<String> {
    let (mut programs, mut groups) = (HashSet::new(), String::new());
    for process in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let folder = process.path();
        // Not a process, or not this user's.
        let Ok(program) = fs::read_link(folder.join("exe")) else {
            continue;
        };
        programs.insert(program);
        if let Ok(group) = fs::read_to_string(folder.join("cgroup")) {
            groups.push_str(&group);
        }
    }
    let groups = groups.replace("\\x2d", "-");
    apps.iter()
        .map(|app| &app.found)
        .filter(|app| {
            let program = fs::canonicalize(&app.program).unwrap_or_default();
            let runner = program
                .file_name()
                .and_then(|name| name.to_str())
                .is_none_or(runs_others);
            (!runner && programs.contains(&program)) || in_group(&groups, &app.id)
        })
        .map(|app| app.id.clone())
        .collect()
}

/// `python3.12` runs others as `python3` does.
fn runs_others(program: &str) -> bool {
    RUNNERS.contains(&program.split('.').next().unwrap_or(program))
}

/// Whether `groups` has `app-<desktop>-<name>-<number>.scope`, or a service's
/// `app-<name>@<text>.service`.
fn in_group(groups: &str, id: &str) -> bool {
    let Some(name) = Path::new(id).file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    groups
        .split(['/', '\n'])
        .filter(|part| part.starts_with("app-"))
        .any(|part| {
            part.split_once(name).is_some_and(|(before, after)| {
                // `firefox-esr` is not `firefox`.
                let (number, _) = after.split_once('.').unwrap_or((after, ""));
                let number = number.strip_prefix('-').unwrap_or("none");
                let ours = number.bytes().all(|byte| byte.is_ascii_digit());
                before.ends_with('-') && (ours || after.starts_with('@') || after == ".service")
            })
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn write(folder: &Path, name: &str, text: &str) {
        let file = folder.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("[Desktop Entry]\nType=Application\n{text}")).unwrap();
    }

    #[test]
    fn the_users_entries_stand_for_the_systems() {
        let root = tempfile::tempdir().unwrap();
        let (own, shared) = (root.path().join("own"), root.path().join("shared"));
        write(&own, "a.desktop", "Name=Mine\nExec=/bin/sh\n");
        write(&own, "b.desktop", "Name=B\nExec=/bin/sh\nHidden=true\n");
        write(&shared, "a.desktop", "Name=Theirs\nExec=/bin/sh\n");
        write(&shared, "b.desktop", "Name=B\nExec=/bin/sh\n");
        write(
            &shared,
            "kde/c.desktop",
            "Name=C\nExec=env A=b /bin/sh %U\n",
        );
        write(
            &shared,
            "gone.desktop",
            "Name=Gone\nExec=/no/such/program\n",
        );
        write(
            &shared,
            "quiet.desktop",
            "Name=Q\nExec=/bin/sh\nNoDisplay=true\n",
        );
        write(
            &shared,
            "kde-only.desktop",
            "Name=K\nExec=/bin/sh\nOnlyShowIn=KDE;\n",
        );
        let mut names: Vec<String> = find(&[own, shared], &[], "GNOME")
            .unwrap()
            .into_iter()
            .map(|app| app.name)
            .collect();
        names.sort();
        assert_eq!(names, ["C", "Mine"]);
        assert_eq!(find(&[root.path().join("none")], &[], ""), None);
    }

    #[test]
    fn a_name_in_the_users_language_is_shown_and_the_other_still_finds() {
        let root = tempfile::tempdir().unwrap();
        let text = "Name=Files\nName[fr]=Fichiers\nGenericName[fr]=Gestionnaire\n\
                    Keywords=folder;disk;\nExec=/bin/sh %U\nIcon=files\n";
        write(root.path(), "f.desktop", text);
        let app = &find(&[root.path().to_owned()], &["fr".to_owned()], "").unwrap()[0];
        assert_eq!(app.name, "Fichiers");
        assert_eq!(app.words, ["Files", "Gestionnaire", "folder", "disk"]);
        assert_eq!(app.picture, "files");
    }

    #[test]
    fn a_control_group_names_the_app() {
        let groups = "0::/user.slice/app.slice/app-gnome-org.gnome.Nautilus-4121.scope\n\
                      0::/user.slice/app.slice/app-flatpak-com.spotify.Client-9.scope\n";
        assert!(in_group(
            groups,
            "/usr/share/applications/org.gnome.Nautilus.desktop"
        ));
        assert!(in_group(groups, "/x/com.spotify.Client.desktop"));
        assert!(!in_group(groups, "/x/Nautilus.desktop"));
        assert!(in_group("0::/app-firefox@1f.service", "/x/firefox.desktop"));
        assert!(!in_group(
            "0::/app-gnome-firefox-esr-9.scope",
            "/x/firefox.desktop"
        ));
        assert!(!in_group(groups, "/x/org.gnome.desktop"));
    }

    #[test]
    fn this_program_runs() {
        let program = std::env::current_exe().unwrap();
        let app = |id: &str, program: &Path| Found {
            id: id.to_owned(),
            program: program.to_string_lossy().into_owned(),
            ..Found::default()
        };
        let mut apps = crate::apps::Apps::default();
        apps.update(vec![
            app("me", &program),
            app("no", Path::new("/bin/nothing")),
        ]);
        assert_eq!(running(&apps.all), HashSet::from(["me".to_owned()]));
    }
}
