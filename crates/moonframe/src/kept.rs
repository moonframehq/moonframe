//! What `--check` says of a window an agent wrote (Simple's) that would lose
//! what the user ticks or types in it.

use {
    moonframe_core::{Roots, Workspace},
    moonframe_providers::Capabilities,
    std::path::Path,
};

const PROBLEM: &str = "`init` ignores `previous`, so what the user ticks or types here is lost at \
                       the next launch and at your next edit. Start it with `local state = \
                       previous or {}`, then fill in each missing field (`state.done = state.done \
                       or {}`)";

/// The mods in `own`, the user's folder, that forget: where agents write
/// them. Those the app ships may well mean to start over.
pub(crate) fn forgetful(
    workspace: &Workspace,
    roots: &Roots,
    own: &Path,
    capabilities: &Capabilities,
) -> Vec<(String, String)> {
    if !moonframe_providers::agents_build(roots, capabilities) {
        return Vec::new();
    }
    // As the layers' paths are, which `--user` may give relative.
    let own = std::path::absolute(own).unwrap_or_else(|_| own.to_owned());
    workspace
        .forgetful(&own.join("mods"))
        .into_iter()
        .map(|name| (name.to_owned(), PROBLEM.to_owned()))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, moonframe_core::AppLayer, std::fs};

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
                // A product in apps/, else a sample in examples/.
                path: ["apps", "examples"]
                    .map(|top| root.join(top).join(app))
                    .into_iter()
                    .find(|path| path.is_dir())
                    .unwrap_or_else(|| root.join("examples").join(app)),
                keep: Vec::new(),
            }),
            None,
            user.path().to_owned(),
        );
        let workspace = Workspace::open(roots.clone(), false);
        forgetful(&workspace, &roots, user.path(), &Capabilities::default())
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

    #[test]
    fn a_mod_the_app_ships_may_start_over() {
        let dir = tempfile::tempdir().unwrap();
        let shipped = dir.path().join("app");
        for (path, text) in [
            ("mods/fresh/main.luau", FORGETS),
            (
                "providers/chat/provider.toml",
                "kind = 'native'\n[settings]\nbuilds = true\n",
            ),
        ] {
            let file = shipped.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let roots = Roots::from(shipped.as_path());
        let workspace = Workspace::open(roots.clone(), false);
        let none = Capabilities::default();
        let own = dir.path().join("user");
        assert!(forgetful(&workspace, &roots, &own, &none).is_empty());
        // It is the folder that spares it.
        assert_eq!(forgetful(&workspace, &roots, &shipped, &none).len(), 1);
    }
}
