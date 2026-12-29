//! Simple's plugin selection, shared by the shell benchmark and regression tests.

use {
    super::{AppLayer, Roots, Workspace},
    serde::Deserialize,
    std::{fs, path::Path},
};

#[derive(Deserialize)]
struct Manifest {
    app: App,
}

#[derive(Deserialize)]
struct App {
    plugins_on: Vec<String>,
    requires: Vec<String>,
}

fn manifest(repo: &Path) -> Result<App, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(repo.join("apps/simple/moonframe.toml"))?;
    Ok(toml::from_str::<Manifest>(&text)?.app)
}

/// Read each checkout's own defaults, including when benchmarking main.
pub(super) fn defaults(repo: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(manifest(repo)?.plugins_on)
}

/// Match Simple's window startup. The Components catalogue and its demos
/// load separately, only if the user opens that window.
pub(super) fn open<'a>(
    repo: &Path,
    user: &Path,
    plugins: impl IntoIterator<Item = &'a str>,
) -> Result<Workspace, Box<dyn std::error::Error>> {
    let folder = repo.join("apps/simple");
    let mut packages = manifest(repo)?
        .requires
        .iter()
        .map(|source| folder.join(source).canonicalize())
        .collect::<Result<Vec<_>, _>>()?;
    for name in plugins {
        let path = repo.join("examples/plugins").join(name);
        if !path.is_dir() {
            return Err(format!("missing plugin {}", path.display()).into());
        }
        packages.push(path);
    }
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
