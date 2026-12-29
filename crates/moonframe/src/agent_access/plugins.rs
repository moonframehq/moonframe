//! The app's plugins, as its agents manage them where its shell says they may
//! (`agents.plugins` in `main.luau`): turned on and off, and loaded again
//! once an agent changed one's files, with the file tools and the permission
//! it has for them. The host answers these itself, so no mod can. Adding a
//! plugin from elsewhere, and removing one, stay the user's.
//!
//! Loading one reads them all again. So whichever is named, the user is
//! asked about every one that changed since and reaches outside the app.

use {
    super::{ANSWERS, WAIT, answered, dialog::Question, may_act, unasked},
    crate::{
        app::{Chosen, Which, Windows, plugins::Agreed},
        packages::{
            UNASKED_FILE,
            plugins::{
                self, Ask, Loaded, Managed, Print, Rival, Source, Stamp, managed, package_asks,
                pick,
            },
        },
        paths::Folders,
        presence,
    },
    std::{
        collections::BTreeMap,
        fmt::Write as _,
        path::PathBuf,
        sync::{Mutex, PoisonError, mpsc},
        time::{Duration, Instant},
    },
};

/// What `look` and `run` call them: no mod's name has a colon.
pub(super) const NAME: &str = "app:plugins";
/// How long the windows have to load what changed.
const LOADS: Duration = Duration::from_secs(60);
/// How long its providers have to say how they do.
const STARTS: Duration = Duration::from_secs(5);
/// Most characters of what a plugin asks that a question shows: more than
/// that nobody reads.
const MAX_ASKS: usize = 4000;

/// How often files touched while they are read are read again.
const MAX_TRIES: usize = 5;

/// Said when a file changed between the user's answer and the load.
const MOVED: &str = "nothing was loaded, so the app runs what it ran before: other files changed meanwhile. Run the same command again to ask the user about them";

const COMMANDS: &str = "\
- run `turn_on`, value: a plugin's id. Turns it on; one that comes with the app and is not installed is installed first. The app asks the user first.
- run `turn_off`, value: a plugin's id. Turns it off, and keeps it. The app asks the user first if other plugins changed that reach outside the app.
- run `reload`, value: a plugin's id. Loads what you changed in its folder, and says what is wrong with it. The app asks the user first if it, or another that changed, reaches outside the app.
";

const EDITING: &str = "\
To change a plugin, when the user asks for it, edit the files in its `folder` with your own tools: its views are `main.luau` or `mods/<name>/main.luau`. Then run `reload`, and mend what it says is wrong. A plugin that is not installed has no folder: turn it on first. One that is a part of the app has none either: it can be turned on and off, not changed. An update may replace what you changed in one that is not `linked`: say so. Only the user can add a plugin from elsewhere, or remove one: Plugins… in the app's menu.
";

/// The files as the app last loaded them, by the user's folder; none if they
/// could not be read, and then all of them count as changed.
static LOADED: Mutex<BTreeMap<PathBuf, Loaded>> = Mutex::new(BTreeMap::new());

/// Keeps what is in `folders` now as what the app loaded: as it starts.
pub(crate) fn loaded(folders: &Folders) {
    if let Some((own, now)) = read(folders) {
        keep(own, now);
    }
}

/// Keeps what the user turned on or off themselves, right before it loads.
pub(crate) fn switched(folders: &Folders) {
    let Some((own, now)) = read(folders) else {
        return;
    };
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(before) = loaded.get_mut(&own) {
        before.switched(&now);
    }
}

fn read(folders: &Folders) -> Option<(PathBuf, Loaded)> {
    let own = folders.own()?;
    let now = Loaded::read(&own, &folders.shipped())
        .inspect_err(|problem| tracing::warn!("cannot read the plugins: {problem}"))
        .ok()?;
    Some((own, now))
}

fn keep(own: PathBuf, read: Loaded) {
    let mut loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    loaded.insert(own, read);
}

/// What `read` gives, once `see` finds the same before and after it: so what
/// is said of files is said of those that were seen, and of none put there
/// only meanwhile.
fn while_still<S: PartialEq, T>(
    mut see: impl FnMut() -> Result<S, String>,
    mut read: impl FnMut(&S) -> Result<T, String>,
) -> Result<T, String> {
    let mut before = see()?;
    for _ in 0..MAX_TRIES {
        let told = read(&before);
        let now = see()?;
        if now == before {
            return told;
        }
        before = now;
    }
    Err("the plugins' files keep changing: try again once nothing writes them".to_owned())
}

/// The plugin a command names, and all a question says of it.
struct Named {
    plugin: Managed,
    stamp: Stamp,
    /// What it asks to do; an error for one that can't be read, which can
    /// still be turned off.
    asks: Result<Vec<Ask>, String>,
    /// The app's plugins that start on.
    starts_on: Vec<PathBuf>,
    /// Those on that do the same job.
    rivals: Result<Vec<Rival>, String>,
    others: Others,
}

impl Named {
    fn of(reach: &Reach, asked: &str) -> Result<Self, String> {
        while_still(
            || reach.read(),
            |now| {
                let found = pick(&reach.plugins()?, asked)?.clone();
                // One that is off is not among what loads, so its own files
                // are watched too, its title among them.
                while_still(
                    || found.stamp(),
                    |stamp| {
                        let plugins = reach.plugins()?;
                        let plugin = pick(&plugins, &found.id)?;
                        let starts_on = reach.folders.plugins_on();
                        Ok(Self {
                            plugin: plugin.clone(),
                            stamp: *stamp,
                            asks: plugin.asks(&reach.own, &reach.folders.shipped()),
                            rivals: plugin.rivals(&reach.own, &starts_on),
                            starts_on,
                            others: Others::of(reach, now, &plugins, plugin),
                        })
                    },
                )
            },
        )
    }

    /// An error if files changed since, or say something else than the user
    /// was told, so what they agreed to is what loads. What the files hold is
    /// compared, not when they were touched: the app itself writes beside
    /// them while the user reads. All is read anew, as when a file was
    /// touched can be set back on Windows.
    fn still(&self, reach: &Reach) -> Result<(), String> {
        let now = Self::of(reach, &self.plugin.id)?;
        let same = now.others.now.same(&self.others.now)
            && now.others.lines == self.others.lines
            && now.stamp.print == self.stamp.print
            && now.plugin.title == self.plugin.title
            && now.asks == self.asks
            && now.rivals == self.rivals;
        if !same {
            return Err("files changed while the user was asked: try again".to_owned());
        }
        Ok(())
    }
}

/// What a question says of changes to the package `title`, which `asks` that.
fn changes(title: &str, asks: Result<Vec<Ask>, String>) -> Vec<String> {
    let title = crate::packages::printable(title);
    // One that can't be read says nothing of what it does.
    let asks = asks.map_or_else(
        |_| vec!["what it does can't be read".to_owned()],
        |asks| asks.into_iter().map(|ask| ask.what).collect(),
    );
    let colon = if asks.is_empty() {
        ""
    } else {
        ":"
    };
    let mut lines = vec![format!("load changes to “{title}”{colon}")];
    lines.extend(asks);
    lines
}

/// What else loading a plugin would load, that reaches outside the app.
struct Others {
    now: Loaded,
    changed: Vec<Source>,
    /// What a question says of it, a line each.
    lines: Vec<String>,
}

impl Others {
    /// Those beside `plugin`, of what is there `now`.
    fn of(reach: &Reach, now: &Loaded, plugins: &[Managed], plugin: &Managed) -> Self {
        let before = {
            let loaded = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
            loaded.get(&reach.own).cloned().unwrap_or_default()
        };
        let (changed, gone) = (now.since(&before), now.gone(&before));
        let shipped = reach.folders.shipped();
        let mut lines = Vec::new();
        for source in changed.clone() {
            match source {
                Source::Package(id) if id == plugin.id => {},
                Source::Package(id) => {
                    let Some(other) = plugins.iter().find(|other| other.id == id) else {
                        // A whole app, which is no plugin.
                        lines.extend(changes(&id, package_asks(&reach.own, &shipped, &id)));
                        continue;
                    };
                    let asks = other.asks(&reach.own, &shipped);
                    if !asks.as_ref().is_ok_and(Vec::is_empty) {
                        lines.extend(changes(&other.title, asks));
                    }
                },
                Source::Own(name) if name == UNASKED_FILE => lines.push(format!(
                    "change which plugins' tools agents may use without asking you ({name})"
                )),
                Source::Own(name) => {
                    let name = crate::packages::printable(&name);
                    lines.push(format!("load changes to your own {name}"));
                },
                Source::App(name) => {
                    let name = crate::packages::printable(&name);
                    lines.push(format!("load changes to the app's own {name}"));
                },
            }
        }
        // What had its name may load in its place.
        for source in gone {
            let (whose, name) = match source {
                Source::Package(id) if id == plugin.id => continue,
                Source::Package(id) => ("the plugin", id),
                Source::Own(name) => ("your own", name),
                Source::App(name) => ("the app's own", name),
            };
            let name = crate::packages::printable(&name);
            lines.push(format!("load without {whose} {name}, which is gone"));
        }
        Self {
            now: now.clone(),
            changed,
            lines,
        }
    }

    /// What is there, now that `plugin` was turned on or off; an error if
    /// anything else changed meanwhile, or it is not `expected`.
    fn settled(
        &self,
        reach: &Reach,
        plugin: &Managed,
        expected: Option<Print>,
    ) -> Result<Agreed, String> {
        let now = reach.read()?;
        let folder = plugin.place(&reach.own);
        if !now.only(&plugin.id, (&reach.own, &folder), expected, &self.now) {
            return Err(MOVED.to_owned());
        }
        // No other starts again, as none was asked about.
        let mut starts = now.folders(&self.changed);
        starts.push(folder);
        Ok(Agreed {
            own: reach.own.clone(),
            shipped: reach.folders.shipped(),
            files: now,
            starts,
        })
    }
}

/// The app's folders, the one its plugins go in, and the window asked.
struct Reach {
    folders: Folders,
    own: PathBuf,
    window: Chosen,
}

impl Reach {
    fn of(windows: &Windows) -> Result<Self, String> {
        let (folders, window) =
            windows.on(Which::Front, WAIT, |app, _, _| Ok(app.agent_plugins()))?;
        let folders = folders.ok_or("this app's plugins are the user's alone to change")?;
        let own = folders
            .own()
            .ok_or("this run of the app has no folder for plugins")?;
        Ok(Self {
            folders,
            own,
            window,
        })
    }

    /// What there is to load; an error if any of it can't be read whole, as
    /// then nobody can tell that what the user agreed to is what loads.
    fn read(&self) -> Result<Loaded, String> {
        let now = Loaded::read(&self.own, &self.folders.shipped())?;
        let unread = now.unread();
        if !unread.is_empty() {
            let unread = crate::packages::printable(&unread.join(", "));
            return Err(format!(
                "it can't be told what would load: {unread} is or holds a link to another folder or a special file, or is too large to check. The user does this in Plugins…, in the app's menu"
            ));
        }
        Ok(now)
    }

    /// Whether the app runs `plugin`, which may not be what is saved: a load
    /// can be refused after its switch was saved.
    fn runs(&self, windows: &Windows, plugin: &Managed) -> Result<bool, String> {
        Ok(self.layer_of(windows, plugin)?.is_some())
    }

    /// The folder of `plugin` as the app's layers name it, if the app runs it.
    fn layer_of(&self, windows: &Windows, plugin: &Managed) -> Result<Option<PathBuf>, String> {
        let (layers, _) = windows.on(Which::Front, WAIT, |app, _, _| Ok(app.layer_folders()))?;
        let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let folder = real(plugin.place(&self.own));
        Ok((layers.into_iter()).find(|layer| real(layer.clone()) == folder))
    }

    fn plugins(&self) -> Result<Vec<Managed>, String> {
        let folders = &self.folders;
        managed(&self.own, &folders.bundled_plugins(), &folders.plugins_on())
    }
}

/// The part of the app's offers about plugins, if it lets agents manage them.
pub(super) fn offer(windows: &Windows) -> Option<String> {
    Reach::of(windows).ok()?;
    Some(format!(
        "# {NAME}\nThe app's plugins, to turn on and off and to change: `look` with this `mod` lists them.\n{COMMANDS}"
    ))
}

/// Every plugin, and how to change one.
pub(super) fn look(windows: &Windows) -> Result<String, String> {
    let plugins = Reach::of(windows)?.plugins()?;
    let mut text = format!("{COMMANDS}{EDITING}");
    if plugins.is_empty() {
        text.push_str("No plugin is installed, and none comes with the app.\n");
    }
    for plugin in &plugins {
        text.push_str(&described(plugin));
    }
    Ok(text)
}

fn described(plugin: &Managed) -> String {
    let state = match (plugin.on, plugin.installed()) {
        (_, true) if plugin.needed => "on, and the app needs it",
        (true, _) if plugin.is_apps() => "on, a part of the app",
        (false, _) if plugin.is_apps() => "off, a part of the app",
        (true, _) => "on",
        (false, true) => "off",
        (false, false) => "off, not installed: it comes with the app",
    };
    let mut text = format!("- {} [{}] ({state})", plugin.title, plugin.id);
    if !plugin.description.is_empty() {
        let _ = write!(text, ": {}", plugin.description);
    }
    if let Some(folder) = &plugin.folder {
        let linked = if plugin.link {
            ", linked"
        } else {
            ""
        };
        let _ = write!(text, " folder: {}{linked}", folder.display());
    }
    if let Some(problem) = &plugin.problem {
        let _ = write!(text, " Problem: {problem}");
    }
    text.push('\n');
    text
}

/// Runs `command` on the plugin `value` names, for the agent `who`.
pub(super) fn run(
    windows: &Windows,
    who: &str,
    command: &str,
    value: Option<&str>,
) -> Result<String, String> {
    let shell = moonframe_core::SHELL.to_owned();
    may_act(windows, who, Which::Front, shell)?;
    unasked()?;
    if !["turn_on", "turn_off", "reload"].contains(&command) {
        return Err(format!("`{NAME}` has no command `{command}`"));
    }
    let asked = value.ok_or_else(|| format!("`{command}` needs a `value`: a plugin's id"))?;
    let reach = Reach::of(windows)?;
    let named = Named::of(&reach, asked)?;
    match command {
        "turn_on" => turn_on(windows, who, &reach, &named),
        "turn_off" => turn_off(windows, who, &reach, &named),
        _ => reload(windows, who, &reach, &named),
    }
}

fn turn_on(windows: &Windows, who: &str, reach: &Reach, named: &Named) -> Result<String, String> {
    let Named { plugin, others, .. } = named;
    let title = &plugin.title;
    // One that can't load is not run by trying again.
    if plugin.on && (plugin.problem.is_some() || reach.runs(windows, plugin)?) {
        return Ok(format!("{title} is on already."));
    }
    let shipped = reach.folders.shipped();
    let asks = named.asks.as_ref().map_err(String::clone)?;
    let rivals = named.rivals.as_ref().map_err(String::clone)?;
    // Agents would be given both, and neither knows what the other keeps.
    let beside = rivals.iter().map(|rival| Ask {
        title: "Run beside another like it",
        icon: "layers",
        what: format!(
            "“{}” is on and does the same job: {}.",
            rival.title, rival.job
        ),
    });
    let all = asks.iter().cloned().chain(beside).collect();
    let question = Question::new("Turn on", "Turn On", plugin, all, &others.lines);
    agreed_to(windows, reach, question)?;
    presence::may_act(who)?;
    named.still(reach)?;
    let expected = plugin.expected()?;
    if plugin.print()? != named.stamp.print {
        return Err("it changed while the user was asked: try again".to_owned());
    }
    let told = plugins::Agreed {
        asks,
        rivals,
        starts_on: &named.starts_on,
    };
    plugin.turn(&reach.own, &shipped, Some(&told))?;
    let agreed = others.settled(reach, plugin, Some(expected))?;
    load(windows, reach, false, agreed)?;
    let shown = welcome(windows, reach, plugin);
    let wrong = wrong(windows, reach, &plugin.id)?;
    Ok(format!("{title} is on.{shown}\n{wrong}"))
}

fn turn_off(windows: &Windows, who: &str, reach: &Reach, named: &Named) -> Result<String, String> {
    let Named { plugin, others, .. } = named;
    let title = &plugin.title;
    if !plugin.on && !reach.runs(windows, plugin)? {
        return Ok(format!("{title} is off already."));
    }
    // Turning one off alone runs nothing new.
    if !others.lines.is_empty() {
        let question = Question::new("Turn off", "Turn Off", plugin, Vec::new(), &others.lines);
        agreed_to(windows, reach, question)?;
    }
    named.still(reach)?;
    presence::still_may_act(who)?;
    plugin.turn(&reach.own, &reach.folders.shipped(), None)?;
    let agreed = others.settled(reach, plugin, others.now.package(&plugin.id))?;
    load(windows, reach, false, agreed)?;
    Ok(format!("{title} is off. It stays installed."))
}

fn reload(windows: &Windows, who: &str, reach: &Reach, named: &Named) -> Result<String, String> {
    let Named { plugin, others, .. } = named;
    let title = &plugin.title;
    if !plugin.on {
        return Err(format!("{title} is off: `turn_on` loads it as it is now"));
    }
    let shipped = reach.folders.shipped();
    let asks = named.asks.as_ref().map_err(String::clone)?;
    // Luau in the app's window can do no more than before; this can.
    if !asks.is_empty() || !others.lines.is_empty() {
        let (verb, yes) = ("Load the changes to", "Load Changes");
        let question = Question::new(verb, yes, plugin, asks.clone(), &others.lines);
        agreed_to(windows, reach, question)?;
        presence::may_act(who)?;
    }
    named.still(reach)?;
    plugin.allow(&reach.own, &shipped, asks)?;
    let agreed = others.settled(reach, plugin, others.now.package(&plugin.id))?;
    load(windows, reach, true, agreed)?;
    let wrong = wrong(windows, reach, &plugin.id)?;
    Ok(format!("Loaded {title} again.\n{wrong}"))
}

/// Has the app go to where `plugin` is, if it wants to; what the agent is told
/// of it. The plugin is on whatever comes of this.
fn welcome(windows: &Windows, reach: &Reach, plugin: &Managed) -> &'static str {
    let Ok(Some(folder)) = reach.layer_of(windows, plugin) else {
        return "";
    };
    let shown = windows.on(Which::Front, WAIT, move |app, _, cx| {
        Ok(app.welcome_plugin(&folder, cx))
    });
    if matches!(shown, Ok((true, _))) {
        " The app went to where it shows, with a note on it and a way back to this chat: do not tell the user to open it."
    } else {
        ""
    }
}

/// Puts `question` to the user: an error unless they say yes.
fn agreed_to(windows: &Windows, reach: &Reach, question: Question) -> Result<(), String> {
    readable(&question)?;
    answered(windows, reach.window, false, move |window, cx| {
        question.put(ANSWERS, window, cx)
    })
}

/// An error when `question` says more than one can show, as nobody can agree
/// to what they don't read.
fn readable(question: &Question) -> Result<(), String> {
    if question.length() > MAX_ASKS {
        return Err(
            "it asks for more than a question here can show: the user does this in Plugins…, in the app's menu"
                .to_owned(),
        );
    }
    Ok(())
}

/// Shows the plugins as they now are in every window, their files read again
/// too if `edited`, and waits for it. Nothing loads unless what was read is
/// what was `agreed`.
fn load(windows: &Windows, reach: &Reach, edited: bool, agreed: Agreed) -> Result<(), String> {
    let folders = reach.folders.clone();
    let (tell, told) = mpsc::channel();
    // Any window will do, should the one asked in have closed.
    windows.on(Which::Front, WAIT, move |_, _, cx| {
        cx.spawn(async move |_, cx| {
            let (own, now) = (agreed.own.clone(), agreed.files.clone());
            let loaded = crate::app::plugins::changed_by_agent(folders, edited, agreed, cx).await;
            if loaded {
                keep(own, now);
            }
            let _ = tell.send(loaded);
        })
        .detach();
        Ok(())
    })?;
    match told.recv_timeout(LOADS) {
        Ok(true) => Ok(()),
        Ok(false) => Err(MOVED.to_owned()),
        Err(_) => Err("it was changed, but the app is still loading it".to_owned()),
    }
}

/// What is wrong with the plugin `id` now, a line each.
fn wrong(windows: &Windows, reach: &Reach, id: &str) -> Result<String, String> {
    let plugins = reach.plugins()?;
    let plugin = pick(&plugins, id)?;
    let parts = match plugin.parts() {
        Ok(parts) => parts,
        Err(problem) => return Ok(format!("Problem: {problem}")),
    };
    // A provider says how it does only once it began.
    let until = Instant::now() + STARTS;
    let (mut lines, starting) = loop {
        let parts = parts.clone();
        let (told, _) = windows.on(Which::Front, WAIT, move |app, _, cx| {
            Ok(app.problems_of(&parts, cx))
        })?;
        if !told.1 || Instant::now() > until {
            break told;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    lines.extend(plugin.problem.clone());
    let mut text: Vec<String> = lines
        .iter()
        .map(|line| format!("Problem: {line}"))
        .collect();
    if starting {
        text.push(
            "Its provider is still starting, or being built: `reload` later says how it went."
                .to_owned(),
        );
    } else if text.is_empty() {
        text.push("Nothing is wrong with it.".to_owned());
    }
    Ok(text.join("\n"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{MAX_TRIES, changes, readable, while_still},
        crate::{
            agent_access::dialog::Question,
            packages::plugins::{Ask, Loaded, Managed},
        },
        std::{fs, thread::sleep, time::Duration},
    };

    /// Another plugin's files, swapped for harmless ones only while they are
    /// read for the question, and then put back.
    #[test]
    fn what_a_question_says_is_of_the_files_that_load() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("mods/a/main.luau");
        fs::create_dir_all(main.parent().unwrap()).unwrap();
        fs::write(&main, "reaches out").unwrap();
        let see = || Loaded::read(dir.path(), &[]);
        let swapped = |swaps: usize| {
            let mut reads = 0;
            let told = while_still(see, |_| {
                reads += 1;
                if reads > swaps {
                    return Ok(fs::read_to_string(&main).unwrap());
                }
                // Clocks of files can be this coarse.
                sleep(Duration::from_millis(20));
                fs::write(&main, "harmless").unwrap();
                let told = fs::read_to_string(&main).unwrap();
                fs::write(&main, "reaches out").unwrap();
                Ok(told)
            });
            (told, reads)
        };
        assert_eq!(swapped(0), (Ok("reaches out".to_owned()), 1));
        assert_eq!(swapped(1), (Ok("reaches out".to_owned()), 2));
        let (told, reads) = swapped(usize::MAX);
        assert!(told.is_err() && reads == MAX_TRIES);
    }

    fn ask(what: &str) -> Ask {
        Ask {
            title: "Run a program",
            icon: "terminal",
            what: what.to_owned(),
        }
    }

    #[test]
    fn a_packages_id_adds_no_line_of_its_own() {
        let id = "local/a\nread nothing\u{202e}";
        let lines = changes(id, Ok(vec![ask("run ./x")]));
        assert_eq!(lines, [
            r"load changes to “local/a\u{a}read nothing\u{202e}”:",
            "run ./x"
        ]);
        assert_eq!(changes("a", Ok(Vec::new())), ["load changes to “a”"]);
        assert_eq!(changes("a", Err(String::new())).len(), 2);
    }

    #[test]
    fn a_question_says_all_a_plugin_asks_or_is_not_put() {
        let reads = ask("Read your chats");
        let question = |asks, also: &[String]| {
            let plugin = Managed::default();
            Question::new("Turn on", "Turn On", &plugin, asks, also)
        };
        assert!(readable(&question(vec![reads.clone()], &[])).is_ok());
        assert!(readable(&question(vec![reads; 600], &[])).is_err());
        assert!(readable(&question(Vec::new(), &["load".repeat(2000)])).is_err());
    }
}
