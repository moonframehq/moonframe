//! Simple's plugin selection, shared by the shell benchmark and regression tests.

use {
    super::{AppLayer, Roots, Workspace},
    std::{fs, path::Path},
};

struct App {
    plugins_on: Vec<String>,
    requires: Vec<String>,
}

/// Parses a TOML string array `key = [...]` (single-line or multi-line) inside
/// `[section]` without pulling `toml` into `moonframe-core`'s dev-dependencies.
fn string_list(text: &str, section: &str, key: &str) -> Result<Vec<String>, String> {
    let mut in_section = false;
    let mut collecting = false;
    let mut raw = String::new();
    for line in text.lines() {
        let code = line.split('#').next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        if !collecting && code.starts_with('[') && code.ends_with(']') {
            in_section = code == format!("[{section}]");
            continue;
        }
        if !in_section {
            continue;
        }
        let chunk = if collecting {
            code
        } else {
            let Some((lhs, rhs)) = code.split_once('=') else {
                continue;
            };
            if lhs.trim() != key {
                continue;
            }
            let rhs = rhs.trim();
            let Some(after) = rhs.strip_prefix('[') else {
                return Err(format!("`{key}` is not a TOML array"));
            };
            collecting = true;
            after
        };
        if let Some((before, _)) = chunk.split_once(']') {
            raw.push_str(before);
            let mut items = Vec::new();
            for part in raw.split(',') {
                let item = part.trim();
                if item.is_empty() {
                    continue;
                }
                let Some(value) = item.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
                    return Err(format!("`{key}` entry `{item}` is not a quoted string"));
                };
                items.push(value.to_owned());
            }
            return Ok(items);
        }
        raw.push_str(chunk);
        raw.push(',');
    }
    Err(format!("missing `[{section}] {key}`"))
}

fn manifest(repo: &Path) -> Result<App, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(repo.join("apps/simple/moonframe.toml"))?;
    Ok(App {
        plugins_on: string_list(&text, "app", "plugins_on")?,
        requires: string_list(&text, "app", "requires")?,
    })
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
