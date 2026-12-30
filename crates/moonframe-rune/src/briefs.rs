//! Plugin briefs (`app:brief`) shared with new local chats on the Rune backend.

use {
    moonframe_core::Workspace,
    std::sync::{Mutex, Once, OnceLock},
};

#[derive(Default)]
struct Snapshot {
    plain: Vec<(String, String)>,
    window: Vec<(String, String)>,
}

static BRIEFS: OnceLock<Mutex<Snapshot>> = OnceLock::new();
static REGISTERED: Once = Once::new();

fn store() -> &'static Mutex<Snapshot> {
    BRIEFS.get_or_init(|| Mutex::new(Snapshot::default()))
}

/// Registers Rune's brief providers with `moonframe-providers` once per process.
pub(crate) fn install() {
    REGISTERED.call_once(|| {
        moonframe_providers::mcp::offer_words(briefs);
        moonframe_providers::mcp::offer_window_words(window_briefs);
    });
}

/// Handles `app:brief` from `from`, refusing unauthorized senders and refreshing
/// the shared brief snapshot.
pub(crate) fn apply(workspace: &mut Workspace, from: &str, brief: Option<moonframe_core::Brief>) {
    if let Err(problem) = workspace.brief(from, brief) {
        let problem = moonframe_core::Error::new(format!("`app:brief`: {problem}"));
        workspace.refuse(from, problem);
        return;
    }
    sync(workspace);
}

/// Refreshes the cached plugin briefs from `workspace`.
pub(crate) fn sync(workspace: &Workspace) {
    let snapshot = Snapshot {
        plain: workspace.briefs(),
        window: workspace.window_briefs(),
    };
    *store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
}

/// What a new local chat is told by plugins (`window = false`).
pub(crate) fn briefs() -> Option<String> {
    let snapshot = store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    told_by(&snapshot.plain)
}

/// What window-building chats alone are told by plugins (`window = true`).
pub(crate) fn window_briefs() -> Option<String> {
    let snapshot = store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    told_by(&snapshot.window)
}

fn told_by(briefs: &[(String, String)]) -> Option<String> {
    let told: Vec<String> = briefs
        .iter()
        .map(|(name, text)| format!("# From the plugin {name}\n{text}"))
        .collect();
    (!told.is_empty()).then(|| told.join("\n\n"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::Ui,
        moonframe_core::{Request, Roots},
        std::{fs, path::Path},
    };

    fn write(root: &Path, relative: &str, body: &str) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    #[test]
    fn brief_requests_populate_plain_and_window_words() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "app/main.luau",
            "return mod { view = function() return ui.text 'hi' end }",
        );
        write(
            dir.path(),
            "plugin/mods/general/main.luau",
            r#"return mod {
                init = function()
                    return {}, { { to = "app:brief", msg = { text = "Always brief." } } }
                end,
                view = function() return ui.row {} end,
            }"#,
        );
        write(
            dir.path(),
            "plugin/mods/win/main.luau",
            r#"return mod {
                init = function()
                    return {}, { { to = "app:brief", msg = { text = "Window only.", window = true } } }
                end,
                view = function() return ui.row {} end,
            }"#,
        );
        let plugin = dir.path().join("plugin");
        let roots = Roots::with_packages(dir.path().join("app"), vec![plugin.clone()], None)
            .trusting(&plugin);
        let ui = Ui::open(roots, None);
        let requests = ui.shared.workspace_mut().take_requests();
        for (from, request) in requests {
            if let Request::Brief(brief) = request {
                apply(&mut ui.workspace_mut(), &from, brief);
            }
        }
        assert_eq!(
            briefs().as_deref(),
            Some("# From the plugin general\nAlways brief.")
        );
        assert_eq!(
            window_briefs().as_deref(),
            Some("# From the plugin win\nWindow only.")
        );
        apply(&mut ui.workspace_mut(), "win", None);
        assert_eq!(window_briefs(), None);
        assert_eq!(
            briefs().as_deref(),
            Some("# From the plugin general\nAlways brief.")
        );
    }
}
