//! The app's plugins, as its agents manage them where its shell says they may
//! (`agents.plugins` in `main.luau`): turned on and off, and loaded again
//! once an agent changed one's files, with the file tools and the permission
//! it has for them. The host answers these itself, so no mod can. Adding a
//! plugin from elsewhere, and removing one, stay the user's.

use {
    super::{WAIT, confirmed, may_act, unasked},
    crate::{
        app::{Chosen, Which, Windows},
        packages::plugins::{Managed, managed, named},
        paths::Folders,
        presence,
    },
    std::{fmt::Write as _, path::PathBuf, sync::mpsc, time::Duration},
};

/// What `look` and `run` call them: no mod's name has a colon.
pub(super) const NAME: &str = "app:plugins";
/// How long the windows have to load what changed.
const LOADS: Duration = Duration::from_secs(60);
/// Most characters of what a plugin asks that a question shows.
const MAX_ASKS: usize = 450;

const COMMANDS: &str = "\
- run `turn_on`, value: a plugin's id. Turns it on; one that comes with the app and is not installed is installed first. The app asks the user first.
- run `turn_off`, value: a plugin's id. Turns it off, and keeps it.
- run `reload`, value: a plugin's id. Loads what you changed in its folder, and says what is wrong with it. The app asks the user first for one that reaches outside the app.
";

const EDITING: &str = "\
To change a plugin, when the user asks for it, edit the files in its `folder` with your own tools: its views are `main.luau` or `mods/<name>/main.luau`. Then run `reload`, and mend what it says is wrong. A plugin that is not installed has no folder: turn it on first. An update may replace what you changed in one that is not `linked`: say so. Only the user can add a plugin from elsewhere, or remove one: Plugins… in the app's menu.
";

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

    fn plugins(&self) -> Result<Vec<Managed>, String> {
        managed(&self.own, &self.folders.bundled_plugins())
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
    let plugin = named(&plugins, asked)?;
    match command {
        "turn_on" => turn_on(windows, who, &reach, plugin),
        "turn_off" => turn_off(windows, who, &reach, plugin),
        _ => reload(windows, who, &reach, plugin),
    }
}

fn turn_on(
    windows: &Windows,
    who: &str,
    reach: &Reach,
    plugin: &Managed,
) -> Result<String, String> {
    let title = &plugin.title;
    if plugin.on {
        return Ok(format!("{title} is on already."));
    }
    let shipped = reach.folders.shipped();
    let asks = plugin.asks(&reach.own, &shipped)?;
    let question = format!("Turn on the plugin “{title}”?");
    confirmed(windows, reach.window, &question, &about(&asks)?, None)?;
    presence::may_act(who)?;
    plugin.turn(&reach.own, &shipped, true, &asks)?;
    load(windows, reach, false)?;
    let wrong = wrong(windows, reach, &plugin.id)?;
    Ok(format!("{title} is on.\n{wrong}"))
}

fn turn_off(
    windows: &Windows,
    who: &str,
    reach: &Reach,
    plugin: &Managed,
) -> Result<String, String> {
    let title = &plugin.title;
    if !plugin.on {
        return Ok(format!("{title} is off already."));
    }
    presence::still_may_act(who)?;
    plugin.turn(&reach.own, &reach.folders.shipped(), false, &[])?;
    load(windows, reach, false)?;
    Ok(format!("{title} is off. It stays installed."))
}

fn reload(windows: &Windows, who: &str, reach: &Reach, plugin: &Managed) -> Result<String, String> {
    let title = &plugin.title;
    if !plugin.on {
        return Err(format!("{title} is off: `turn_on` loads it as it is now"));
    }
    let shipped = reach.folders.shipped();
    let asks = plugin.asks(&reach.own, &shipped)?;
    // Luau in the app's window can do no more than before; this can.
    if !asks.is_empty() {
        let question = format!("Load the changes to the plugin “{title}”?");
        confirmed(windows, reach.window, &question, &about(&asks)?, None)?;
        presence::may_act(who)?;
        if plugin.asks(&reach.own, &shipped)? != asks {
            return Err("it changed while the user was asked: try again".to_owned());
        }
    }
    load(windows, reach, true)?;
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
/// too if `edited`, and waits for it.
fn load(windows: &Windows, reach: &Reach, edited: bool) -> Result<(), String> {
    let folders = reach.folders.clone();
    let (tell, told) = mpsc::channel();
    // Any window will do, should the one asked in have closed.
    windows.on(Which::Front, WAIT, move |_, _, cx| {
        cx.spawn(async move |_, cx| {
            crate::app::plugins::changed_by_agent(folders, edited, cx).await;
            let _ = tell.send(());
        })
        .detach();
        Ok(())
    })?;
    told.recv_timeout(LOADS)
        .map_err(|_| "it was changed, but the app is still loading it".to_owned())
}

/// What is wrong with the plugin `id` now, a line each.
fn wrong(windows: &Windows, reach: &Reach, id: &str) -> Result<String, String> {
    let plugins = reach.plugins()?;
    let plugin = named(&plugins, id)?;
    let mods = plugin.mods.clone();
    let (mut lines, _) = windows.on(Which::Front, WAIT, move |app, _, _| {
        Ok(app.problems_of(&mods))
    })?;
    lines.extend(plugin.problem.clone());
    Ok(match lines.is_empty() {
        true => "Nothing is wrong with it.".to_owned(),
        false => lines
            .iter()
            .map(|line| format!("Problem: {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
    })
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
