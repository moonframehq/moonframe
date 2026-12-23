//! What `--check` says of a window an agent wrote (Simple's) that would lose
//! what the user ticks or types in it.

use {
    moonframe_core::{Roots, Workspace},
    moonframe_providers::Capabilities,
};

const PROBLEM: &str = "`init` ignores `previous`, so what the user ticks or types here is lost at \
                       the next launch and at your next edit. Start it with `local state = \
                       previous or {}`, then fill in each missing field (`state.done = state.done \
                       or {}`)";

/// The mods in the user's own folder that forget, where agents write them.
/// Elsewhere a mod may well mean to start over.
pub(crate) fn forgetful(
    workspace: &Workspace,
    roots: &Roots,
    capabilities: &Capabilities,
) -> Vec<(String, String)> {
    if !moonframe_providers::agents_build(roots, capabilities) {
        return Vec::new();
    }
    let Some(own) = roots.app_layers().last() else {
        return Vec::new();
    };
    workspace
        .forgetful(&own.join("mods"))
        .into_iter()
        .map(|name| (name.to_owned(), PROBLEM.to_owned()))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_core::AppLayer,
        std::{fs, path::Path},
    };

    const FORGETS: &str = "return mod { init = function() return { done = {} } end, \
                           update = function() end, view = function() return ui.text('') end }";

    fn checked(app: &str) -> Vec<String> {
        let user = tempfile::tempdir().unwrap();
        for (name, source) in [
            ("window-1", FORGETS.to_owned()),
            (
                "window-2",
                FORGETS.replace("function() return {", "function(p) return p or {"),
            ),
        ] {
            let folder = user.path().join("mods").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("main.luau"), source).unwrap();
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let roots = Roots::profile(
            root.join("app"),
            [root.join("examples/projects")],
            Some(AppLayer {
                path: root.join("examples").join(app),
                keep: Vec::new(),
            }),
            None,
            user.path().to_owned(),
        );
        let workspace = Workspace::open(roots.clone(), false);
        forgetful(&workspace, &roots, &Capabilities::default())
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    #[test]
    fn simple_names_the_window_that_forgets() {
        assert_eq!(checked("simple"), ["window-1"]);
    }

    #[test]
    fn an_app_whose_agents_write_no_windows_is_left_alone() {
        assert!(checked("projects").is_empty());
    }
}
