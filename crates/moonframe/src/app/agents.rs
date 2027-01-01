//! What the window's mods offer agents, for `agent_access`.

use {
    super::*,
    std::{
        collections::BTreeSet,
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// Whose agent calls a mod's tool, as the app knows it and never as the agent
/// says.
#[derive(Clone, Debug, Default)]
pub(crate) struct Caller {
    /// The window of its chat; empty for an agent that is of none.
    pub(crate) window: String,
    /// The computer it runs on, by name, when that is not this one.
    pub(crate) host: Option<String>,
}

impl Caller {
    /// Adds who calls, and when, to the message a mod gets of a call: Luau has
    /// no clock of its own.
    fn sign(self, msg: &mut Data) {
        let Data::Map(fields) = msg else {
            return;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        fields.insert(
            "at".to_owned(),
            i64::try_from(now).unwrap_or_default().into(),
        );
        if !self.window.is_empty() {
            fields.insert("by".to_owned(), self.window.as_str().into());
        }
        if let Some(host) = &self.host {
            fields.insert("host".to_owned(), host.as_str().into());
        }
    }
}

impl MoonframeApp {
    /// What each mod offers agents.
    pub(crate) fn agent_offers(&self) -> Vec<moonframe_core::AgentOffer> {
        self.workspace.agent_offers()
    }

    /// The tools each mod gives agents.
    pub(crate) fn agent_tools(&self) -> Vec<moonframe_core::AgentTools> {
        self.workspace.agent_tools()
    }

    pub(crate) fn agent_tool(
        &self,
        name: &str,
        tool: &str,
    ) -> Result<moonframe_core::AgentTool, String> {
        self.workspace.agent_tool(name, tool).cloned()
    }

    /// Sends the mod `name` the call `id` of its `tool`, for the agent `who`,
    /// unless the user stopped it since. The mod is told whose it is.
    pub(crate) fn call_for_agent(
        &mut self,
        who: Caller,
        (name, tool): (&str, &moonframe_core::AgentTool),
        (args, id): (Data, &str),
        asked: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        crate::presence::still_may_act(&who.window)?;
        let mut msg = self.workspace.agent_call((name, tool), args, id, asked)?;
        who.sign(&mut msg);
        self.workspace.link_agent_call(name, &mut msg);
        self.deliver(name, msg, cx);
        Ok(())
    }

    /// Keeps what the mod `from` tells new chats, if it may.
    pub(super) fn brief_request(&mut self, from: &str, brief: Option<moonframe_core::Brief>) {
        if let Err(problem) = self.workspace.brief(from, brief) {
            let problem = Error::new(format!("`app:brief`: {problem}"));
            self.workspace.refuse(from, problem);
        }
    }

    /// Follows a start or a reload in the tools chats are given: no new one
    /// takes an agent started with others.
    pub(super) fn sweep_agents(&self) {
        crate::agent_access::tools::offered(self.workspace.agent_tools());
    }

    /// The mod `asked` names, as it shows, and those agents may use the
    /// view of; an error when that is not one.
    pub(crate) fn agent_view(&self, asked: &str) -> Result<(String, BTreeSet<String>), String> {
        let name = self.workspace.agent_view(asked)?;
        // What stands in the shell is looked at by its own name.
        let may = if self.workspace.guards_view(&name) {
            BTreeSet::from([name.clone()])
        } else {
            self.workspace.agent_views()
        };
        Ok((name, may))
    }

    /// What the mod `asked` shows, an element a line, and what is wrong with
    /// it: nothing of a mod it was put in.
    pub(crate) fn look_at(&self, asked: &str, cx: &App) -> Result<String, String> {
        let name = self.workspace.looked_as(asked)?;
        let own = |owner: &str| moonframe_core::agent_mod(owner) == name;
        let (mut text, owners) = match self.read_view(&name, &own, cx) {
            Ok(tree) => (tree.lines(), tree.owners),
            // One that never loaded has no view, only what is wrong.
            Err(why) => {
                let owners = BTreeSet::from([name.clone()]);
                match self.view_problems(&owners).is_empty() {
                    true => return Err(why),
                    false => ("It shows nothing.\n".to_owned(), owners),
                }
            },
        };
        for problem in self.view_problems(&owners) {
            text.push_str(&format!("Problem: {problem}\n"));
        }
        Ok(text)
    }

    /// What to ask the user before `command` of the mod `name`, if anything,
    /// and what it does.
    pub(crate) fn agent_question(
        &self,
        name: &str,
        command: &str,
        value: Option<&str>,
    ) -> Option<(String, String)> {
        self.workspace.agent_question(name, command, value)
    }

    /// Sends the mod `name` what its `command` says, for an agent.
    pub(crate) fn run_for_agent(
        &mut self,
        name: &str,
        command: &str,
        value: Option<&str>,
        asked: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (to, msg) = self.workspace.agent_command(name, command, value, asked)?;
        self.deliver(&to, msg, cx);
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::Caller, moonframe_core::Data};

    /// What an agent passes is in `args`: it can't say who it is.
    #[test]
    fn a_call_says_whose_it_is_and_when() {
        let signed = |window: &str, host: Option<&str>| {
            let mut msg = Data::map([("tool", "post".into())]);
            let who = Caller {
                window: window.to_owned(),
                host: host.map(str::to_owned),
            };
            who.sign(&mut msg);
            msg
        };
        let here = signed("window-3", None);
        assert_eq!(here.get("tool"), Some(&"post".into()));
        assert_eq!(here.get("by"), Some(&"window-3".into()));
        assert_eq!(here.get("host"), None);
        assert!(here.get("at").and_then(Data::as_i64).unwrap() > 1_700_000_000);
        let there = signed("window-4", Some("Studio"));
        assert_eq!(there.get("host"), Some(&"Studio".into()));
        // An agent of no chat is told as none, never as an empty name.
        assert_eq!(signed("", None).get("by"), None);
    }
}
