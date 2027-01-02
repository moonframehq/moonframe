//! What a new chat's first prompt is told besides what the user wrote.

use {
    crate::{Chats, lock, place},
    std::path::{Path, PathBuf},
};

/// Only windows in this profile. A worktree may also be named `window-3`.
/// Compare the paths as supplied by `place::own` without touching the disk.
pub(crate) fn is_window_cwd(cwd: &Path, user: &Path) -> bool {
    if cwd.strip_prefix(user).ok().and_then(Path::parent) != Some(Path::new("mods")) {
        return false;
    }
    let Some(name) = cwd.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some(rest) = name.strip_prefix("window-") else {
        return false;
    };
    !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
}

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
        let window_words = moonframe_providers::editable()
            .and_then(place::user)
            .is_some_and(|user| is_window_cwd(&cwd, user))
            .then(moonframe_providers::mcp::window_words)
            .flatten();
        let told = [
            context,
            moonframe_providers::mcp::words(),
            window_words,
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

#[cfg(test)]
mod tests {
    use {super::is_window_cwd, std::path::Path};

    #[test]
    fn window_cwd_matches_only_numbered_window_folders() {
        let user = Path::new("/tmp/profile");
        let window = |path: &str| is_window_cwd(&user.join(path), user);
        assert!(window("mods/window-1"));
        assert!(window("mods/window-42"));
        assert!(!window("mods/window-"));
        assert!(!window("mods/window-abc"));
        assert!(!window("worktrees/window-42"));
        assert!(!window("worktrees/mods/window-42"));
        assert!(!window("learn"));
        assert!(!window("ideas"));
    }
}
