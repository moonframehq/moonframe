//! What the window's mods offer agents, for `agent_access`.

use {super::*, std::collections::BTreeSet};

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

    /// Sends the mod `name` the call `id` of its `tool`, for the agent of the
    /// chat `who`, unless the user stopped it since.
    pub(crate) fn call_for_agent(
        &mut self,
        who: &str,
        (name, tool): (&str, &moonframe_core::AgentTool),
        (args, id): (Data, &str),
        asked: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        crate::presence::still_may_act(who)?;
        let msg = self.workspace.agent_call((name, tool), args, id, asked)?;
        self.deliver(name, msg, cx);
        Ok(())
    }

    /// Keeps what the mod `from` tells new chats, if it may.
    pub(super) fn brief_request(&mut self, from: &str, text: Option<String>) {
        let told = self.workspace.may_brief(from).and_then(|()| {
            let beside: Vec<&str> = self.workspace.of_its_plugin(from).collect();
            crate::agent_access::tools::brief(from, &beside, text)
        });
        if let Err(problem) = told {
            let problem = Error::new(format!("`app:brief`: {problem}"));
            self.workspace.refuse(from, problem);
        }
    }

    /// Follows a reload in what new chats are given: forgets what mods told
    /// them that no longer may, or are gone, and has none take an agent
    /// started with other tools.
    pub(super) fn sweep_agents(&self) {
        use crate::agent_access::tools;
        tools::keep_briefs(|name| self.workspace.may_brief(name).is_ok());
        tools::offered(self.workspace.agent_tools());
    }

    /// The mod `asked` names, as it shows, and those agents may use the
    /// view of; an error when that is not one.
    pub(crate) fn agent_view(&self, asked: &str) -> Result<(String, BTreeSet<String>), String> {
        let name = self.workspace.agent_view(asked)?;
        Ok((name, self.workspace.agent_views()))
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
