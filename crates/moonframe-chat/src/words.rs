//! What a new chat's first prompt is told besides what the user wrote.

use {
    crate::{Chats, lock},
    std::path::PathBuf,
};

impl Chats {
    /// `context`, after the words the app has for new chats while `id` is one.
    pub(super) fn with_words(&self, id: &str, context: Option<String>) -> Option<String> {
        // They are of the app's own tools, which an agent elsewhere has not.
        let fresh = lock(&self.state)
            .chat(id)
            .filter(|chat| chat.fresh && chat.host.is_none())
            .map(|chat| {
                let tool = chat.may_have(moonframe_env::SERVER);
                (PathBuf::from(&chat.cwd), chat.agent.clone(), tool)
            });
        let Some((cwd, agent, tool)) = fresh else {
            return context;
        };
        let told = [
            context,
            moonframe_providers::mcp::words(),
            // The SSH key made for agents, or how to get one.
            moonframe_env::words(&cwd, &agent, tool),
        ];
        let told: Vec<String> = told.into_iter().flatten().collect();
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    /// The context `start` gave chat `id`, while its first prompt is unsent.
    pub(super) fn start_context(&self, owner: &str, id: &str) -> Option<String> {
        let state = lock(&self.state);
        state
            .chat(id)
            .filter(|chat| chat.owner == owner)
            .and_then(|chat| chat.context.clone())
    }
}
