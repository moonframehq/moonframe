//! The app's plugins, as its agents manage them where its shell says they may
//! (`agents.plugins` in `main.luau`): turned on and off, and loaded again
//! once an agent changed one's files, with the file tools and the permission
//! it has for them. The host answers these itself, so no mod can. Adding a
//! plugin from elsewhere, and removing one, stay the user's.
//!
//! Loading one reads them all again. So whichever is named, the user is
//! asked about every one that changed since and reaches outside the app.

use {
    super::{WAIT, confirmed, may_act, unasked},
    crate::{
        app::{Chosen, Which, Windows, plugins::Agreed},
        packages::plugins::{self, Loaded, Managed, Print, Source, managed, pick},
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
/// Most characters of what a plugin asks that a question shows.
const MAX_ASKS: usize = 450;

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

/// What else loading a plugin would load, that reaches outside the app.
struct Others {
    now: Loaded,
    changed: Vec<Source>,
    /// What a question says of it, a line each.
    lines: Vec<String>,
}

impl Others {
    /// Those beside `plugin`.
    fn of(reach: &Reach, plugins: &[Managed], plugin: &Managed) -> Result<Self, String> {
        let now = reach.read()?;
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
                        lines.push(format!("load changes to {id}"));
                        continue;
                    };
                    // One that can't be read says nothing of what it does.
                    let asks = other
                        .asks(&reach.own, &shipped)
                        .unwrap_or_else(|_| vec!["what it does can't be read".to_owned()]);
                    if !asks.is_empty() {
                        lines.push(format!("load changes to “{}”:", other.title));
                        lines.extend(asks);
                    }
                },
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
        Ok(Self {
            now,
            changed,
            lines,
        })
    }

    /// An error if files changed since, so what the user agreed to is what
    /// loads.
    fn still(&self, reach: &Reach) -> Result<(), String> {
        match reach.read()?.same(&self.now) {
            true => Ok(()),
            false => Err("files changed while the user was asked: try again".to_owned()),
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
        let (layers, _) = windows.on(Which::Front, WAIT, |app, _, _| Ok(app.layer_folders()))?;
        let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let folder = real(plugin.place(&self.own));
        Ok(layers.into_iter().any(|layer| real(layer) == folder))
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
    let plugins = reach.plugins()?;
    let plugin = pick(&plugins, asked)?;
    let others = Others::of(&reach, &plugins, plugin)?;
    match command {
        "turn_on" => turn_on(windows, who, &reach, plugin, &others),
        "turn_off" => turn_off(windows, who, &reach, plugin, &others),
        _ => reload(windows, who, &reach, plugin, &others),
    }
}

fn turn_on(
    windows: &Windows,
    who: &str,
    reach: &Reach,
    plugin: &Managed,
    others: &Others,
) -> Result<String, String> {
    let title = &plugin.title;
    // One that can't load is not run by trying again.
    if plugin.on && (plugin.problem.is_some() || reach.runs(windows, plugin)?) {
        return Ok(format!("{title} is on already."));
    }
    let shipped = reach.folders.shipped();
    let asks = plugin.asks(&reach.own, &shipped)?;
    let starts_on = reach.folders.plugins_on();
    let rivals = plugin.rivals(&reach.own, &starts_on)?;
    // Agents would be given both, and neither knows what the other keeps.
    let beside = rivals.iter().map(|rival| {
        let job = &rival.job;
        format!(
            "run beside “{}”, which does the same job: {job}",
            rival.title
        )
    });
    let beside: Vec<String> = beside.collect();
    let print = plugin.print()?;
    let question = format!("Turn on the plugin “{title}”?");
    let all = [&asks[..], &beside[..], &others.lines[..]].concat();
    confirmed(windows, reach.window, &question, &about(&all)?, None)?;
    presence::may_act(who)?;
    others.still(reach)?;
    let expected = plugin.expected()?;
    if plugin.print()? != print {
        return Err("it changed while the user was asked: try again".to_owned());
    }
    let told = plugins::Agreed {
        asks: &asks,
        rivals: &rivals,
        starts_on: &starts_on,
    };
    plugin.turn(&reach.own, &shipped, Some(&told))?;
    let agreed = others.settled(reach, plugin, Some(expected))?;
    load(windows, reach, false, agreed)?;
    let wrong = wrong(windows, reach, &plugin.id)?;
    Ok(format!("{title} is on.\n{wrong}"))
}

fn turn_off(
    windows: &Windows,
    who: &str,
    reach: &Reach,
    plugin: &Managed,
    others: &Others,
) -> Result<String, String> {
    let title = &plugin.title;
    if !plugin.on && !reach.runs(windows, plugin)? {
        return Ok(format!("{title} is off already."));
    }
    // Turning one off alone runs nothing new.
    if !others.lines.is_empty() {
        let question = format!("Turn off the plugin “{title}”?");
        let about = about(&others.lines)?;
        confirmed(windows, reach.window, &question, &about, None)?;
    }
    others.still(reach)?;
    presence::still_may_act(who)?;
    plugin.turn(&reach.own, &reach.folders.shipped(), None)?;
    let agreed = others.settled(reach, plugin, others.now.package(&plugin.id))?;
    load(windows, reach, false, agreed)?;
    Ok(format!("{title} is off. It stays installed."))
}

fn reload(
    windows: &Windows,
    who: &str,
    reach: &Reach,
    plugin: &Managed,
    others: &Others,
) -> Result<String, String> {
    let title = &plugin.title;
    if !plugin.on {
        return Err(format!("{title} is off: `turn_on` loads it as it is now"));
    }
    let shipped = reach.folders.shipped();
    let asks = plugin.asks(&reach.own, &shipped)?;
    // Luau in the app's window can do no more than before; this can.
    let all = [&asks[..], &others.lines[..]].concat();
    if !all.is_empty() {
        let question = format!("Load the changes to the plugin “{title}”?");
        confirmed(windows, reach.window, &question, &about(&all)?, None)?;
        presence::may_act(who)?;
    }
    others.still(reach)?;
    plugin.allow(&reach.own, &shipped, &asks)?;
    let agreed = others.settled(reach, plugin, others.now.package(&plugin.id))?;
    load(windows, reach, true, agreed)?;
    let wrong = wrong(windows, reach, &plugin.id)?;
    Ok(format!("Loaded {title} again.\n{wrong}"))
}

/// What a question says a plugin may do; an error when that is more than one
/// can show, as nobody can agree to what they can't read.
fn about(asks: &[String]) -> Result<String, String> {
    if asks.is_empty() {
        return Ok("It only draws in the app's window.".to_owned());
    }
    let asks = asks.join("\n");
    if asks.chars().count() > MAX_ASKS {
        return Err(
            "it asks for more than a question here can show: the user does this in Plugins…, in the app's menu"
                .to_owned(),
        );
    }
    Ok(format!("It asks to:\n{asks}"))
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
mod tests {
    use super::about;

    #[test]
    fn a_question_says_all_a_plugin_asks_or_is_not_put() {
        let one = ["Read your chats".to_owned()];
        assert!(about(&one).is_ok_and(|text| text.contains("Read your chats")));
        assert!(about(&[]).is_ok());
        assert!(about(&vec!["Read your chats".to_owned(); 60]).is_err());
    }
}
