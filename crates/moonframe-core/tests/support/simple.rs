//! Simple's plugin selection, shared by the shell benchmark and regression tests.

use {
    super::{AppLayer, Roots, Workspace},
    std::path::Path,
};

#[path = "simple_manifest.rs"]
mod simple_manifest;

/// Read each checkout's own defaults, including when benchmarking main.
pub(super) fn defaults(repo: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(simple_manifest::manifest(repo)?.plugins_on)
}

/// Match Simple's window startup. The Components catalogue and its demos
/// load separately, only if the user opens that window.
pub(super) fn open<'a>(
    repo: &Path,
    user: &Path,
    plugins: impl IntoIterator<Item = &'a str>,
) -> Result<Workspace, Box<dyn std::error::Error>> {
    let folder = repo.join("apps/simple");
    let plugins = plugins.into_iter().map(str::to_owned).collect::<Vec<_>>();
    let packages = simple_manifest::packages(repo, Some(&plugins))?;
    let app = AppLayer {
        path: folder,
        keep: Vec::new(),
    };
    let mut roots = Roots::profile(
        repo.join("app"),
        packages.iter().cloned(),
        Some(app),
        None,
        user.to_owned(),
    );
    for path in packages {
        roots = roots.trusting(&path);
    }
    Ok(Workspace::open_for_window(
        roots,
        false,
        None,
        Default::default(),
    ))
}
