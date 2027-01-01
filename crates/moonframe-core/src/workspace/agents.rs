//! What agents may do in the app: the mods that say so (`agents` in their
//! `mod { ... }`), with the commands and view each offers.

use {
    super::Workspace,
    crate::{AgentCommand, AgentView, Data, Input, SHELL, chat_window, module::Module},
    std::collections::BTreeSet,
};

/// What one mod offers agents.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentOffer {
    /// The mod, or the mounted copy of it that is drawn (`window-7#w7`).
    pub name: String,
    /// What they may do with its view: closed while it does not show.
    pub view: AgentView,
    pub commands: Vec<AgentCommand>,
    /// What it tells, or what went wrong telling it.
    pub tells: Result<Data, String>,
}

/// What the user answers before an agent runs a command.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentQuestion {
    pub asks: String,
    /// What the command does.
    pub about: String,
    /// What the button that agrees says, where the mod names it.
    pub yes: Option<String>,
}

/// The longest a button that agrees says.
const MAX_YES: usize = 24;

/// What a button that refuses says, wherever in it: "Do Not Delete".
const REFUSES: &[&str] = &[
    "cancel", "decline", "deny", "dismiss", "don't", "never", "no", "not", "nothing", "refuse",
    "reject",
];
/// What refuses when it is all a button says: "Stop Sharing" does something.
const REFUSES_ALONE: &[&str] = &["back", "close", "keep", "stop"];

/// `label` of the mod `owner` as what a button that agrees may say. Not one
/// that reads as a no, nor any of a window an agent wrote, wherever that is
/// mounted: it could have the user agree to what they mean to refuse.
pub(crate) fn yes_says(owner: &str, label: &str) -> Option<String> {
    let mut parts = owner.split('/');
    if parts.any(|part| chat_window(part.split('#').next().unwrap_or(part))) {
        return None;
    }
    let label = label.trim();
    // Nothing that does not show, which could hide what a word is.
    let plain = |one: char| {
        one.is_alphanumeric()
            || one == ' '
            || one.is_ascii_punctuation()
            || "\u{2019}\u{201c}\u{201d}\u{2026}".contains(one)
    };
    if label.chars().count() > MAX_YES || !label.chars().all(plain) {
        return None;
    }
    let words = label.to_lowercase().replace('\u{2019}', "'");
    let words: Vec<&str> = words
        .split(|one: char| !one.is_alphanumeric() && one != '\'')
        .map(|word| word.trim_matches('\''))
        .filter(|word| !word.is_empty())
        .collect();
    let refuses = match words.as_slice() {
        [] => return None,
        [alone] => REFUSES.contains(alone) || REFUSES_ALONE.contains(alone),
        words => words.iter().any(|word| REFUSES.contains(word)),
    };
    (!refuses).then(|| label.to_owned())
}

/// The mod a view belongs to: a component's is the mod that drew it.
pub fn agent_mod(owner: &str) -> &str {
    owner.split('/').next().unwrap_or(owner)
}

impl Workspace {
    fn offering(&self, name: &str) -> Option<&Module> {
        let module = self.slot(name)?.module.as_ref()?;
        module.agents().is_some().then_some(module)
    }

    /// The mods that offer agents anything, the shell first.
    fn offered(&self) -> impl Iterator<Item = (&str, &Module)> {
        let mounted = self.instances.keys().map(String::as_str);
        std::iter::once(SHELL)
            .chain(self.mods.keys().map(String::as_str))
            .chain(mounted.filter(|name| agent_mod(name) == *name))
            .filter_map(|name| Some((name, self.offering(name)?)))
    }

    /// Mods opened in a window of their own.
    pub(crate) fn window_mods(&self) -> impl Iterator<Item = &str> {
        self.mod_windows.keys().map(String::as_str)
    }

    /// Whether agents may manage the app's plugins, which only the shell
    /// says (`agents.plugins`): any other mod could be a plugin.
    pub fn agents_manage_plugins(&self) -> bool {
        self.offering(SHELL)
            .and_then(Module::agents)
            .is_some_and(|agents| agents.plugins)
    }

    /// What each mod offers agents now, the shell first.
    pub fn agent_offers(&self) -> Vec<AgentOffer> {
        let shown = self.shown();
        self.offered()
            .filter_map(|(name, module)| {
                let agents = module.agents()?;
                let view = if shown.contains(name) {
                    agents.view
                } else {
                    AgentView::Closed
                };
                (view != AgentView::Closed || !agents.commands.is_empty()).then(|| AgentOffer {
                    name: name.to_owned(),
                    view,
                    commands: agents.commands.clone(),
                    tells: module
                        .tells(&self.seen_by(name).0)
                        .map_err(|error| error.to_string()),
                })
            })
            .collect()
    }

    /// The mod `asked` names whose view agents may use: itself where it
    /// shows, else the one copy of it that does, as a shell mounts one.
    pub fn agent_view(&self, asked: &str) -> Result<String, String> {
        let name = self.shown_as(asked)?;
        if !self.guards_view(&name) && !self.agent_views().contains(&name) {
            return Err(format!(
                "`{name}` does not offer its view to agents (`agents = true` in its mod)"
            ));
        }
        Ok(name)
    }

    /// The name to look at the mod `asked` under: as it shows, or, of one that
    /// never drew anything, where what is wrong with it is told.
    pub fn looked_as(&self, asked: &str) -> Result<String, String> {
        self.shown_as(asked).or_else(|why| {
            let failed = self.problems().into_iter().find(|(name, _)| {
                name.strip_prefix(asked)
                    .is_some_and(|rest| rest.is_empty() || is_copy(rest))
                    && self.slot(name).is_some_and(|slot| slot.view().is_none())
            });
            failed.map(|(name, _)| name.to_owned()).ok_or(why)
        })
    }

    /// The name the mod `asked` shows under now, itself or its one copy.
    fn shown_as(&self, asked: &str) -> Result<String, String> {
        if self.slot(asked).is_none() {
            return Err(format!("no mod named `{asked}`"));
        }
        let shown = self.shown();
        let mut found = shown.iter().filter(|name| {
            name.strip_prefix(asked)
                .is_some_and(|rest| rest.is_empty() || is_copy(rest))
        });
        let name = match (found.next(), found.next()) {
            (Some(one), None) => one,
            (Some(one), Some(_)) if one == asked => one,
            (Some(_), Some(_)) => {
                return Err(format!("`{asked}` shows more than once: name the copy"));
            },
            (None, _) => return Err(format!("`{asked}` does not show now")),
        };
        Ok(name.clone())
    }

    /// The mods whose view agents may read and use. What another mod draws
    /// inside one is that one's to offer. One that keeps what agents do there
    /// to the user ([`Self::guards_view`]) is not among them.
    pub fn agent_views(&self) -> BTreeSet<String> {
        self.offered()
            .filter(|(name, _)| self.view_access(name) == Some(AgentView::Open))
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    /// Whether the mod that drew `owner`'s view has the user asked before an
    /// agent's acts on it (`view = "ask"`), as the shell has: it holds the
    /// answers to agents' own questions.
    pub fn asks_first(&self, owner: &str) -> bool {
        self.view_access(owner) == Some(AgentView::Ask)
    }

    /// What agents may do with the view of the mod that drew `owner`'s;
    /// `None` until that mod is loaded.
    pub fn view_access(&self, owner: &str) -> Option<AgentView> {
        let module = self.slot(agent_mod(owner))?.module.as_ref()?;
        Some(
            module
                .agents()
                .map_or(AgentView::Closed, |agents| agents.view),
        )
    }

    /// Whether agents see the view of `owner`'s mod as what there is to use,
    /// and what they do there is the user's to say, or to do.
    pub fn guards_view(&self, owner: &str) -> bool {
        self.view_access(owner).is_some_and(AgentView::is_guarded)
    }

    /// The mod and message for `command` of the mod `name`, with what the
    /// agent passed. `asked` says the user said yes, which a command that
    /// needs it is refused without: see [`Self::agent_question`].
    pub fn agent_command(
        &self,
        name: &str,
        command: &str,
        value: Option<&str>,
        asked: bool,
    ) -> Result<(String, Data), String> {
        let offered = self
            .offering(name)
            .and_then(Module::agents)
            .ok_or_else(|| format!("`{name}` offers agents no commands"))?;
        let found = offered
            .commands
            .iter()
            .find(|one| one.name == command)
            .ok_or_else(|| format!("`{name}` has no command `{command}`"))?;
        if found.asks && !asked {
            return Err(format!("the user has to say yes to `{command}` first"));
        }
        let msg = match (&found.value, value) {
            (Some(_), Some(value)) => Input::message(&found.msg, value),
            (Some(what), None) => return Err(format!("`{command}` needs a `value`: {what}")),
            (None, _) => found.msg.clone(),
        };
        Ok((name.to_owned(), msg))
    }

    /// What to ask the user before an agent runs `command` of the mod
    /// `name`; none for one that needs no yes.
    pub fn agent_question(
        &self,
        name: &str,
        command: &str,
        value: Option<&str>,
    ) -> Option<AgentQuestion> {
        let module = self.offering(name)?;
        let commands = &module.agents()?.commands;
        let found = commands
            .iter()
            .find(|one| one.name == command && one.asks)?;
        let about = found.about.clone();
        let said = module.question(&self.seen_by(name).0, command, value);
        if let Ok((Some(asks), yes)) = said {
            let yes = yes.and_then(|yes| yes_says(name, &yes));
            return Some(AgentQuestion { asks, about, yes });
        }
        let asks = match value {
            Some(value) => format!("Let the agent run {command} with \u{201c}{value}\u{201d}?"),
            None => format!("Let the agent run {command}?"),
        };
        Some(AgentQuestion {
            asks,
            about,
            yes: None,
        })
    }
}

/// Whether `rest`, what follows a mod's name, is of a copy of it that a shell
/// mounted, and of nothing in that.
fn is_copy(rest: &str) -> bool {
    rest.starts_with('#') && !rest.contains('/')
}
