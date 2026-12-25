//! What the window's mods offer agents, for `agent_access`.

use {super::*, std::collections::BTreeSet};

impl MoonframeApp {
    /// What each mod offers agents.
    pub(crate) fn agent_offers(&self) -> Vec<moonframe_core::AgentOffer> {
        self.workspace.agent_offers()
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
