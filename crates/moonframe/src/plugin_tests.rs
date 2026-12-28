//! `moonframe mod test DIR...`: runs the tests a plugin brings in its
//! `tests/`, without a window and without starting a provider.

use {
    crate::{
        packages::{self, App, plugins},
        paths::{self, Folders},
    },
    moonframe_core::{
        Data, Workspace,
        plugin_tests::{self, Bench},
    },
    std::{
        cell::RefCell,
        collections::BTreeMap,
        fs,
        path::{Component, Path, PathBuf},
        process::ExitCode,
        rc::Rc,
    },
    tempfile::TempDir,
};

const USAGE: &str = "\
Usage: moonframe mod test [--shipped] DIR...

Runs the tests of the plugin in each DIR, the Luau files in its tests/, with
no window and no provider started. --shipped also checks that it says what a
plugin that comes with an app shows in the Plugins window: a description, and
an icon or a miniature.";

/// The starter, as a test names it.
const STARTER: &str = "moonframe";

/// Runs `words`, those after `mod test`.
pub(crate) fn run(folders: &Folders, words: &[String]) -> ExitCode {
    let (options, dirs): (Vec<&String>, Vec<&String>) =
        words.iter().partition(|word| word.starts_with('-'));
    if dirs.is_empty() || options.iter().any(|option| *option != "--shipped") {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for dir in dirs {
        let dir = Path::new(dir);
        let about = match options.is_empty() {
            true => Ok(()),
            false => shipped(dir),
        };
        match about.and_then(|()| test(folders, dir)) {
            Ok(ran) => {
                for Ran {
                    file,
                    test,
                    problem,
                } in ran
                {
                    match problem {
                        None => println!("ok: {file}: {test}"),
                        Some(problem) => {
                            failed = true;
                            eprintln!("FAILED: {file}: {test}\n  {problem}");
                        },
                    }
                }
            },
            Err(problem) => {
                failed = true;
                eprintln!("FAILED: {}: {problem}", dir.display());
            },
        }
    }
    match failed {
        true => ExitCode::FAILURE,
        false => ExitCode::SUCCESS,
    }
}

struct Ran {
    /// Its file, from the folder the plugin is in: `notes/tests/notes.luau`.
    file: String,
    test: String,
    problem: Option<String>,
}

/// Whether the Plugins window has something to show for `dir`, where it
/// comes with an app.
fn shipped(dir: &Path) -> Result<(), String> {
    let dir = dir.canonicalize().map_err(|error| error.to_string())?;
    let listing = plugins::bundled(&[dir]).pop();
    let listing =
        listing.ok_or("the Plugins window cannot list it; is its moonframe.toml right?")?;
    if listing.description.is_empty() {
        return Err("its moonframe.toml has no `description` of 1 to 160 characters".to_owned());
    }
    if listing.icon.is_none() && listing.miniature.is_none() {
        return Err(
            "it has no icon and no `miniature`; `moonframe mod icon` prints one".to_owned(),
        );
    }
    Ok(())
}

/// Runs the tests of the plugin in `dir`.
fn test(folders: &Folders, dir: &Path) -> Result<Vec<Ran>, String> {
    let dir = dir.canonicalize().map_err(|error| error.to_string())?;
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let mut files: Vec<PathBuf> = fs::read_dir(dir.join("tests"))
        .map_err(|_| "it has no tests/ folder")?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|found| found == "luau"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err("its tests/ folder has no .luau file".to_owned());
    }
    let apps = Rc::new(Apps::new(folders, &dir)?);
    let mut ran = Vec::new();
    for path in files {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let file = format!("{name}/tests/{file}");
        let source = read(&dir, &path).map_err(|error| format!("{file}: {error}"))?;
        let outcomes = plugin_tests::run(&file, &source, apps.clone())
            .map_err(|error| format!("{file}: {error}"))?;
        ran.extend(outcomes.into_iter().map(|outcome| Ran {
            file: file.clone(),
            test: outcome.test,
            problem: outcome.problem,
        }));
    }
    Ok(ran)
}

/// The apps a plugin's tests open it in, each once made.
struct Apps {
    folders: Folders,
    plugin: PathBuf,
    /// The plugin linked in a folder of its own, so nothing of the user's is
    /// read or changed.
    own: TempDir,
    /// Each app linked as a profile, the same way.
    users: RefCell<BTreeMap<String, TempDir>>,
}

impl Apps {
    fn new(folders: &Folders, plugin: &Path) -> Result<Self, String> {
        let own = tempfile::tempdir().map_err(|error| error.to_string())?;
        packages::link(own.path(), &plugin.display().to_string(), &|_| Ok(()))?;
        let linked = plugins::installed(own.path())?.pop();
        let linked = linked.ok_or("it is a whole app, not a plugin")?;
        if let Some(problem) = linked.problem {
            return Err(problem);
        }
        Ok(Self {
            folders: folders.clone(),
            plugin: plugin.to_owned(),
            own,
            users: RefCell::default(),
        })
    }

    /// What the app `name` runs on: the starter; else the app of that name in
    /// the repository the plugin is in; else a profile of the user's.
    fn folders(&self, name: &str) -> Result<Folders, String> {
        let starter = Folders {
            host: None,
            user: None,
            profile: None,
            bundled: None,
            ..self.folders.clone()
        };
        if name == STARTER {
            return Ok(starter);
        }
        let profile = Some(name.to_owned());
        if let Some(user) = self.users.borrow().get(name) {
            let user = Some(user.path().to_owned());
            return Ok(Folders {
                user,
                profile,
                ..starter
            });
        }
        if !packages::valid_name(name) {
            return Err(format!("`{name}` is not an app's name"));
        }
        if let Some(app) = beside(&self.plugin, name) {
            let user = tempfile::tempdir().map_err(|error| error.to_string())?;
            link(&paths::profile(user.path(), name), &app)?;
            let folder = Some(user.path().to_owned());
            self.users.borrow_mut().insert(name.to_owned(), user);
            return Ok(Folders {
                user: folder,
                profile,
                ..starter
            });
        }
        let theirs = Folders {
            profile,
            ..self.folders.clone()
        };
        let found = theirs.own().is_some_and(|own| own.is_dir());
        found.then_some(theirs).ok_or_else(|| {
            format!(
                "no app `{name}` here; `{} app install` adds one",
                paths::name()
            )
        })
    }
}

impl Bench for Apps {
    fn open(&self, name: &str) -> Result<Workspace, String> {
        let roots = self.folders(name)?.roots_with(self.own.path());
        let roots = packages::granting_declared(roots, &self.plugin)?;
        Ok(Workspace::open(roots, false))
    }

    fn json(&self, path: &str) -> Result<Data, String> {
        let inside = Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !inside {
            return Err(format!("`{path}` is not a path in the plugin's folder"));
        }
        let problem = |error: String| format!("{path}: {error}");
        let text = read(&self.plugin, &self.plugin.join(path)).map_err(problem)?;
        let value = serde_json::from_str(&text).map_err(|error| problem(error.to_string()))?;
        moonframe_providers::from_json(&value).map_err(|error| problem(error.to_string()))
    }
}

/// The text of `path`, a file that is really in `plugin`, a canonical folder:
/// a link out of it would have a stranger's tests read, and a failure print,
/// a file of the user's.
fn read(plugin: &Path, path: &Path) -> Result<String, String> {
    let path = path.canonicalize().map_err(|error| error.to_string())?;
    if !path.starts_with(plugin) {
        return Err("it is a link out of the plugin's folder".to_owned());
    }
    fs::read_to_string(path).map_err(|error| error.to_string())
}

/// The app `name` of the repository `plugin` is in, which keeps its apps in
/// `apps/` or `examples/`, as this one does.
fn beside(plugin: &Path, name: &str) -> Option<PathBuf> {
    plugin
        .ancestors()
        .skip(1)
        .flat_map(|folder| ["apps", "examples"].map(|place| folder.join(place).join(name)))
        .find(|folder| matches!(App::read(folder), Ok(Some(app)) if app.name == name))
}

/// Links `app`, and the packages beside it that it requires, in `profile`.
fn link(profile: &Path, app: &Path) -> Result<(), String> {
    packages::link(profile, &app.display().to_string(), &|_| Ok(()))?;
    let requires = App::read(app)?.map(|app| app.requires).unwrap_or_default();
    for source in requires {
        let package = packages::beside(Some(app), &source)?
            .ok_or_else(|| format!("the app requires {source}, which is not beside it"))?;
        packages::link_shipped(profile, &package.display().to_string(), &|_| Ok(()))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn repository() -> PathBuf {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        folder.canonicalize().unwrap()
    }

    fn folders() -> Folders {
        Folders {
            builtin: repository().join("app"),
            host: None,
            user: None,
            profile: None,
            bundled: None,
        }
    }

    /// Every plugin here that brings tests, against this build: a change to
    /// Moonframe or to Simple must not break one.
    #[test]
    fn the_plugins_of_this_repository_pass_their_own_tests() {
        let plugins = fs::read_dir(repository().join("examples/plugins")).unwrap();
        let plugins = plugins.map(|entry| entry.unwrap().path());
        let tested: Vec<PathBuf> = plugins.filter(|dir| dir.join("tests").is_dir()).collect();
        assert!(!tested.is_empty());
        let mut failures = Vec::new();
        for plugin in tested {
            match test(&folders(), &plugin) {
                Ok(ran) => failures.extend(ran.into_iter().filter_map(|ran| {
                    let problem = ran.problem?;
                    Some(format!("{}: {}: {problem}", ran.file, ran.test))
                })),
                Err(problem) => failures.push(format!("{}: {problem}", plugin.display())),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn a_plugin_that_breaks_or_brings_no_tests_fails() {
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("clock");
        let source =
            r#"return mod { region = "right", view = function() return ui.text "Noon" end }"#;
        fs::create_dir_all(plugin.join("mods/clock")).unwrap();
        fs::write(plugin.join("mods/clock/main.luau"), source).unwrap();
        assert!(
            test(&folders(), &plugin)
                .err()
                .unwrap()
                .contains("no tests/")
        );
        assert!(shipped(&plugin).unwrap_err().contains("description"));

        fs::create_dir_all(plugin.join("tests")).unwrap();
        let tests = r#"return {
            ["draws"] = function(test) test.equal(test.open("moonframe").text "clock", "Noon") end,
            ["reads outside"] = function(test) test.json "../secret.json" end,
            ["unknown"] = function(test) test.open "nowhere" end,
        }"#;
        fs::write(plugin.join("tests/clock.luau"), tests).unwrap();
        let ran = test(&folders(), &plugin).unwrap();
        assert_eq!(ran[0].problem, None);
        assert!(ran[1].problem.as_ref().unwrap().contains("not a path"));
        assert!(
            ran[2]
                .problem
                .as_ref()
                .unwrap()
                .contains("no app `nowhere`")
        );
    }

    /// A chat starts only on the user's own click, in a plugin allowed to.
    #[test]
    fn a_plugin_has_what_it_declares_and_a_send_is_the_users_press() {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let file = dir.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("apps/desk/moonframe.toml", "[app]\nname = \"desk\"\n");
        write(
            "apps/desk/main.luau",
            r#"return mod {
                subscribe = { "app/start-chat" },
                update = function(state) return state end,
                view = function() return ui.region "right" end,
            }"#,
        );
        write(
            "ask/mods/ask/main.luau",
            r#"return mod {
                region = "right",
                init = function() return { said = "nothing" } end,
                update = function(state, msg)
                    if msg == "go" then
                        return state, { send "app:start-chat" { text = "Hi", reply = "said" } }
                    end
                    state.said = msg.error or "started"
                    return state
                end,
                view = function(state) return ui.text(state.said) end,
            }"#,
        );
        write(
            "ask/tests/ask.luau",
            r#"return {
                ["a press"] = function(test)
                    local app = test.open "desk"
                    app.send("ask", "go")
                    test.equal(app.text "ask", "started")
                end,
                ["another mod"] = function(test)
                    local app = test.open "desk"
                    app.send("ask", "go", "other")
                    test.has(app.text "ask", "own click")
                end,
            }"#,
        );
        let plugin = dir.path().join("ask");
        let problems = || {
            let ran = test(&folders(), &plugin).unwrap();
            ran.into_iter().map(|ran| ran.problem).collect::<Vec<_>>()
        };
        assert!(problems()[0].is_some(), "it declares nothing");
        write(
            "ask/moonframe.toml",
            "[plugin]\npermissions = [\"chats.start\"]\n",
        );
        assert_eq!(problems(), [None, None]);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_plugin_is_not_read() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().canonicalize().unwrap().join("clock");
        fs::create_dir_all(plugin.join("tests")).unwrap();
        fs::write(plugin.join("own.json"), "{}").unwrap();
        for secret in ["secret.json", "secret.luau"] {
            fs::write(dir.path().join(secret), "\"secret\"").unwrap();
        }
        symlink(dir.path(), plugin.join("out")).unwrap();
        symlink("../secret.json", plugin.join("data.json")).unwrap();
        symlink("own.json", plugin.join("same.json")).unwrap();
        symlink("../../secret.luau", plugin.join("tests/a.luau")).unwrap();
        for path in ["data.json", "out/secret.json", "tests/a.luau"] {
            let problem = read(&plugin, &plugin.join(path)).unwrap_err();
            assert!(problem.contains("link out"), "{path}: {problem}");
        }
        for path in ["own.json", "same.json"] {
            assert_eq!(read(&plugin, &plugin.join(path)).unwrap(), "{}");
        }
    }
}
